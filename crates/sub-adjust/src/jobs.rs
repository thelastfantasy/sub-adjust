//! 批量处理任务，CLI 与 GUI 共用。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use subtitle_core::convert::{Converter as _, ToAss};
use subtitle_core::filter::{self, Layers, Styles};
use subtitle_core::{Filter, FilterExt as _, Format, Rescale, Shift, Subtitle};

#[derive(Debug, Default)]
pub struct Report {
    /// 处理成功的文件：(输入, 输出)。原地修改时两者相同。
    pub succeeded: Vec<(PathBuf, PathBuf)>,
    pub failed: Vec<(PathBuf, String)>,
    /// 处理成功但需要用户留意的情况。
    pub notes: Vec<Note>,
}

/// 一条注意事项。
#[derive(Debug, Clone)]
pub struct Note {
    /// 说明文字，代码（如覆盖标签）用反引号标记，GUI 中按行内代码显示。
    pub message: String,
    /// 涉及的文件。
    pub files: Vec<PathBuf>,
}

impl Note {
    /// 去掉反引号的纯文本，用于命令行输出。
    pub fn plain_message(&self) -> String {
        self.message.replace('`', "")
    }
}

impl Report {
    pub fn total(&self) -> usize {
        self.succeeded.len() + self.failed.len()
    }

    pub fn has_details(&self) -> bool {
        !self.failed.is_empty() || !self.notes.is_empty()
    }

    /// 生成的新文件（不含原地修改的文件）。
    pub fn outputs(&self) -> impl Iterator<Item = &PathBuf> {
        self.succeeded.iter().filter(|(i, o)| i != o).map(|(_, o)| o)
    }

    /// 一句话汇总。
    pub fn headline(&self) -> String {
        format!(
            "共处理 {} 个文件，成功 {} 个，失败 {} 个。",
            self.total(),
            self.succeeded.len(),
            self.failed.len()
        )
    }

    /// 失败原因与注意事项，没有时为空串。
    pub fn details(&self) -> String {
        let mut s = String::new();
        if !self.failed.is_empty() {
            s.push_str("失败原因：");
            for (path, reason) in &self.failed {
                let _ = write!(s, "\n{}: {reason}", display_name(path));
            }
        }
        if !self.notes.is_empty() {
            if !s.is_empty() {
                s.push_str("\n\n");
            }
            s.push_str("注意：");
            for note in &self.notes {
                let _ = write!(s, "\n{}", note.plain_message());
                for file in &note.files {
                    let _ = write!(s, "\n  {}", display_name(file));
                }
            }
        }
        s
    }

    /// 汇总 + 失败原因与注意事项。
    pub fn summary(&self) -> String {
        let details = self.details();
        if details.is_empty() {
            self.headline()
        } else {
            format!("{}\n\n{details}", self.headline())
        }
    }

    /// 记录一个文件的处理结果，成功时附带输出文件路径。
    fn record(&mut self, path: &Path, result: anyhow::Result<PathBuf>) {
        match result {
            Ok(output) => self.succeeded.push((path.to_owned(), output)),
            Err(e) => self.failed.push((path.to_owned(), format!("{e:#}"))),
        }
    }
}

pub fn display_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// 列出目录下（不含子目录）指定格式的字幕文件，按文件名排序。
pub fn scan_dir(dir: &Path, formats: &[Format]) -> std::io::Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && Format::from_path(p).is_some_and(|f| formats.contains(&f)))
        .collect();
    files.sort();
    Ok(files)
}

/// 递归扫描的最大深度，防止符号链接形成环时无限递归。
const MAX_SCAN_DEPTH: usize = 16;

/// 递归列出目录及其子目录中指定格式的字幕文件，按路径排序。
/// 跳过隐藏目录（以 `.` 开头，如 `.git`）；无法读取的子目录忽略，根目录无法读取时返回错误。
pub fn scan_tree(dir: &Path, formats: &[Format]) -> std::io::Result<Vec<PathBuf>> {
    fn walk(dir: &Path, formats: &[Format], depth: usize, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if path.is_dir() {
                if !hidden && depth < MAX_SCAN_DEPTH {
                    let _ = walk(&path, formats, depth + 1, out);
                }
            } else if path.is_file() && Format::from_path(&path).is_some_and(|f| formats.contains(&f)) {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, formats, 0, &mut files)?;
    files.sort();
    Ok(files)
}

pub const ALL_FORMATS: &[Format] = &[Format::Srt, Format::Ass, Format::Ssa];

/// 由界面 / 命令行的选项组合出筛选器。
pub fn selection(layers: Layers, styles: Vec<String>, skip_comments: bool) -> Box<dyn Filter + Send> {
    let base = layers.and(Styles(styles));
    if skip_comments {
        Box::new(base.and(filter::not_comment()))
    } else {
        Box::new(base)
    }
}

/// 平移时间轴，直接覆盖原文件。
pub fn adjust(files: &[PathBuf], shift: Shift, filter: &dyn Filter) -> Report {
    let mut report = Report::default();
    for path in files {
        let result = (|| {
            let mut sub = Subtitle::load(path)?;
            sub.retime(&shift, filter);
            sub.save(path)?;
            Ok(path.clone())
        })();
        report.record(path, result);
    }
    report
}

/// SRT 转 ASS，输出为同目录下的 `<文件名>.converted.ass`。
pub fn convert(files: &[PathBuf], template: &str) -> Report {
    let mut report = Report::default();
    let mut tagged = Vec::new();
    for path in files {
        let result = (|| {
            let Subtitle::Srt(srt) = Subtitle::load(path)? else {
                anyhow::bail!("不是 SRT 文件");
            };
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let out = ToAss {
                template,
                filename: &stem,
            }
            .convert(&srt)?;
            if out.has_positioning {
                tagged.push(path.clone());
            }
            let target = path.with_file_name(format!("{stem}.converted.ass"));
            subtitle_core::save(&out.document, &target)?;
            Ok(target)
        })();
        report.record(path, result);
    }
    if !tagged.is_empty() {
        report.notes.push(Note {
            message: "以下文件含有 `{\\anN}` 定位标签，请检查转换结果：".to_owned(),
            files: tagged,
        });
    }
    report
}

/// 帧率转换，输出为同目录下的 `<原文件名>.<目标帧率>-converted.<扩展名>`。
pub fn rescale(files: &[PathBuf], source_fps: f64, target_fps: f64) -> Report {
    let mut report = Report::default();
    let rescale = Rescale::new(source_fps, target_fps);
    for path in files {
        let result = (|| {
            let mut sub = Subtitle::load(path)?;
            sub.retime(&rescale, &filter::all());
            let name = display_name(path);
            let ext = path.extension().unwrap_or_default().to_string_lossy();
            let target = path.with_file_name(format!("{name}.{target_fps}-converted.{ext}"));
            sub.save(&target)?;
            Ok(target)
        })();
        report.record(path, result);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sub-adjust-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn batch_operations() {
        let dir = tempdir("batch");
        std::fs::write(dir.join("a.srt"), "1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();
        std::fs::write(
            dir.join("b.ass"),
            "[Events]\nFormat: Layer, Start, End, Text\nDialogue: 0,0:00:01.00,0:00:02.00,x\n",
        )
        .unwrap();
        std::fs::write(dir.join("bad.ass"), "garbage").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();

        let files = scan_dir(&dir, ALL_FORMATS).unwrap();
        assert_eq!(files.len(), 3);

        let report = adjust(&files, Shift(500), &filter::all());
        assert_eq!((report.succeeded.len(), report.failed.len()), (2, 1));
        // 原地修改：输出即输入，不算"生成的新文件"
        assert!(report.succeeded.iter().all(|(i, o)| i == o));
        assert_eq!(report.outputs().count(), 0);
        assert!(report.summary().contains("失败原因：\nbad.ass: "));
        assert!(
            std::fs::read_to_string(dir.join("a.srt"))
                .unwrap()
                .contains("00:00:01,500 --> 00:00:02,500")
        );

        let report = convert(&[dir.join("a.srt")], subtitle_core::convert::DEFAULT_TEMPLATE);
        assert!(!report.has_details());
        assert_eq!(report.outputs().collect::<Vec<_>>(), [&dir.join("a.converted.ass")]);
        assert!(
            std::fs::read_to_string(dir.join("a.converted.ass"))
                .unwrap()
                .contains("Title: a\n")
        );

        let report = rescale(&[dir.join("b.ass")], 25.0, 50.0);
        assert!(!report.has_details(), "{}", report.summary());
        assert_eq!(
            report.outputs().collect::<Vec<_>>(),
            [&dir.join("b.ass.50-converted.ass")]
        );
        assert!(
            std::fs::read_to_string(dir.join("b.ass.50-converted.ass"))
                .unwrap()
                .contains("0:00:00.75,0:00:01.25")
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn scan_tree_recurses_and_skips_hidden() {
        let dir = tempdir("tree");
        for sub in ["S1/extra", ".git", "empty"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        for name in ["a.ass", "notes.txt", "S1/b.srt", "S1/extra/c.ssa", ".git/d.srt"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        assert_eq!(
            scan_tree(&dir, ALL_FORMATS).unwrap(),
            [dir.join("S1/b.srt"), dir.join("S1/extra/c.ssa"), dir.join("a.ass")]
        );
        assert_eq!(scan_tree(&dir, &[Format::Srt]).unwrap(), [dir.join("S1/b.srt")]);
        assert_eq!(
            scan_dir(&dir, ALL_FORMATS).unwrap(),
            [dir.join("a.ass")],
            "scan_dir 仍不含子目录"
        );
        assert!(scan_tree(&dir.join("missing"), ALL_FORMATS).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn positioning_note_lists_files() {
        let dir = tempdir("note");
        std::fs::write(dir.join("top.srt"), "1\n00:00:01,000 --> 00:00:02,000\n{\\an8}上\n").unwrap();
        std::fs::write(dir.join("plain.srt"), "1\n00:00:01,000 --> 00:00:02,000\n下\n").unwrap();

        let report = convert(
            &scan_dir(&dir, &[Format::Srt]).unwrap(),
            subtitle_core::convert::DEFAULT_TEMPLATE,
        );
        assert_eq!(report.notes.len(), 1);
        let note = &report.notes[0];
        assert_eq!(note.files, [dir.join("top.srt")]);
        assert!(note.message.contains("`{\\anN}`"));
        // 命令行输出去掉反引号，逐行列出文件
        assert!(
            report
                .details()
                .contains("以下文件含有 {\\anN} 定位标签，请检查转换结果：\n  top.srt")
        );

        std::fs::remove_dir_all(dir).unwrap();
    }
}
