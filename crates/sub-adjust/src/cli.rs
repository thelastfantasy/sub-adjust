use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use clap::{Arg, ArgAction, Args, CommandFactory as _, FromArgMatches as _, Parser, Subcommand};
use subtitle_core::filter::Layers;
use subtitle_core::{Format, Shift};

use crate::jobs::{self, Report};

const EXAMPLES: &str = "\
示例:
  # 不带参数启动图形界面
  sub-adjust

  # 将当前目录下所有字幕提前 2.5 秒
  sub-adjust --offset -2.5

  # 只调整图层 0 和 1
  sub-adjust --offset -2.5 --layers 0,1 example.ass

  # 包含子目录，将所有字幕延后 1.5 秒
  sub-adjust --offset 1.5 -r

  # 将多个字幕文件延后 3 秒
  sub-adjust --offset 3 example.ass example.srt

  # 当前目录下的 SRT 转 ASS，使用自定义模板
  sub-adjust convert --template template.txt

  # 23.976fps 的字幕转换为 25fps
  sub-adjust fps --from 23.976 --to 25 example.ass";

/// 字幕时间轴批量调整、SRT 转 ASS、帧率转换工具。
///
/// 不带参数运行时启动图形界面。未指定文件时作用于当前目录下的所有字幕（不含子目录）。
#[derive(Parser, Debug)]
#[command(version, after_help = EXAMPLES, args_conflicts_with_subcommands = true)]
pub struct Cli {
    #[command(flatten)]
    pub adjust: AdjustArgs,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Args, Debug)]
pub struct AdjustArgs {
    /// 时间偏移量（秒），支持小数；负数为提前，正数为延后
    #[arg(short = 't', long, value_name = "SECONDS", allow_negative_numbers = true)]
    pub offset: Option<f64>,

    /// 只调整这些图层（逗号分隔），默认 all
    #[arg(long, value_name = "LAYERS", requires = "offset")]
    pub layers: Option<String>,

    /// 只调整这些样式（逗号分隔，不区分大小写）
    #[arg(long, value_name = "STYLES", value_delimiter = ',', requires = "offset")]
    pub styles: Vec<String>,

    /// 不调整 Comment 行
    #[arg(long, requires = "offset")]
    pub skip_comments: bool,

    /// 未指定文件时，同时处理子目录中的字幕
    #[arg(short = 'r', long, requires = "offset")]
    pub recursive: bool,

    /// 要处理的字幕文件
    #[arg(value_name = "FILES", requires = "offset")]
    pub inputs: Vec<PathBuf>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// SRT 转 ASS，输出为 <文件名>.converted.ass
    Convert {
        /// ASS 元数据模板文件，{filename} 会被替换为文件名；默认使用内置模板
        #[arg(long, value_name = "FILE")]
        template: Option<PathBuf>,

        /// 未指定文件时，同时转换子目录中的 SRT
        #[arg(short = 'r', long)]
        recursive: bool,

        /// 要转换的 SRT 文件
        #[arg(value_name = "FILES")]
        inputs: Vec<PathBuf>,
    },
    /// 帧率转换，输出为 <原文件名>.<目标帧率>-converted.<扩展名>
    Fps {
        /// 源字幕匹配的视频帧率
        #[arg(long, value_name = "FPS")]
        from: f64,

        /// 目标视频帧率
        #[arg(long, value_name = "FPS")]
        to: f64,

        /// 要转换的字幕文件
        #[arg(value_name = "FILES", required = true)]
        inputs: Vec<PathBuf>,
    },
    /// 检查并安装新版本（图形界面会在后台自动更新，无需手动执行）
    Update,
    /// 启动图形界面
    Gui,
}

impl Cli {
    /// 解析命令行参数；`--help` / `--version` / 参数错误时打印信息并退出。
    pub fn parse_args() -> Self {
        Self::from_arg_matches(&command().get_matches()).unwrap_or_else(|e| e.exit())
    }

    /// 是否应启动图形界面。
    pub fn wants_gui(&self) -> bool {
        matches!(self.command, None | Some(Command::Gui)) && self.adjust.offset.is_none()
    }
}

const HELP_TEMPLATE: &str = "{about-with-newline}\n用法: {usage}\n\n{all-args}{after-help}";

/// 带中文帮助文本的 clap 命令定义，CLI 解析与 GUI 中的"命令行帮助"共用。
pub fn command() -> clap::Command {
    localize(
        Cli::command().disable_version_flag(true).arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help("显示版本号"),
        ),
    )
    .mut_subcommands(localize)
}

/// GUI 中展示的帮助文本（不含终端颜色）。
pub fn help_text() -> String {
    command().render_long_help().to_string()
}

fn localize(cmd: clap::Command) -> clap::Command {
    cmd.help_template(HELP_TEMPLATE)
        .subcommand_help_heading("命令")
        .disable_help_subcommand(true)
        .disable_help_flag(true)
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .action(ArgAction::Help)
                .help("显示帮助"),
        )
        .mut_args(|arg| {
            let heading = if arg.is_positional() { "参数" } else { "选项" };
            arg.help_heading(heading)
        })
}

fn self_update() -> anyhow::Result<()> {
    use crate::update::{self, Outcome};
    let config = update::Config::from_env().map_err(|reason| anyhow::anyhow!("{reason}"))?;
    println!("当前版本 {}，正在检查更新…", update::CURRENT_VERSION);
    match update::prepare(&config)? {
        Outcome::UpToDate => println!("已是最新版本"),
        Outcome::Skipped(reason) => println!("无法自动更新：{reason}"),
        Outcome::Manual(m) => println!(
            "有新版本 {}，但无法自动更新：{}\n请用包管理器更新，或从 {} 重新下载",
            m.version,
            m.reason,
            update::RELEASES_URL
        ),
        Outcome::Available(available) => println!("已更新到 {}", available.stage()?.install()?),
    }
    Ok(())
}

fn files_or_cwd(inputs: Vec<PathBuf>, formats: &[Format], recursive: bool) -> anyhow::Result<Vec<PathBuf>> {
    if !inputs.is_empty() {
        return Ok(inputs);
    }
    let cwd = std::env::current_dir()?;
    let scan = if recursive { jobs::scan_tree } else { jobs::scan_dir };
    let files = scan(&cwd, formats).with_context(|| format!("无法读取目录 {}", cwd.display()))?;
    if files.is_empty() {
        bail!("当前目录中没有找到字幕文件");
    }
    Ok(files)
}

pub fn run(cli: Cli) -> anyhow::Result<()> {
    let report = match cli.command {
        Some(Command::Convert {
            template,
            inputs,
            recursive,
        }) => {
            let template = match template {
                Some(path) => {
                    std::fs::read_to_string(&path).with_context(|| format!("无法读取模板 {}", path.display()))?
                }
                None => subtitle_core::convert::DEFAULT_TEMPLATE.to_owned(),
            };
            jobs::convert(&files_or_cwd(inputs, &[Format::Srt], recursive)?, &template)
        }
        Some(Command::Fps { from, to, inputs }) => {
            if from <= 0.0 || to <= 0.0 {
                bail!("帧率必须大于 0");
            }
            jobs::rescale(&inputs, from, to)
        }
        Some(Command::Update) => return self_update(),
        Some(Command::Gui) => unreachable!("GUI 模式在 main 中处理"),
        None => {
            let args = cli.adjust;
            let offset = args.offset.expect("非 GUI 模式必有 --offset");
            let layers =
                Layers::parse(args.layers.as_deref().unwrap_or("all")).context("图层号必须是逗号分隔的整数")?;
            let selection = jobs::selection(layers, args.styles, args.skip_comments);
            jobs::adjust(
                &files_or_cwd(args.inputs, jobs::ALL_FORMATS, args.recursive)?,
                Shift::from_secs(offset),
                &*selection,
            )
        }
    };
    print_report(&report)
}

fn print_report(report: &Report) -> anyhow::Result<()> {
    let cwd = std::env::current_dir().ok();
    for (input, output) in &report.succeeded {
        let input = relative_to(input, cwd.as_deref());
        if input == relative_to(output, cwd.as_deref()) {
            println!("成功: {}", input.display());
        } else {
            println!(
                "成功: {} → {}",
                input.display(),
                relative_to(output, cwd.as_deref()).display()
            );
        }
    }
    println!("\n{}", report.summary());
    if report.failed.is_empty() {
        Ok(())
    } else {
        std::process::exit(1)
    }
}

/// 相对于当前目录显示路径，当前目录中的文件只显示文件名。
fn relative_to<'a>(path: &'a Path, cwd: Option<&Path>) -> &'a Path {
    cwd.and_then(|cwd| path.strip_prefix(cwd).ok()).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        let matches = command().try_get_matches_from(std::iter::once("sub-adjust").chain(args.iter().copied()))?;
        Cli::from_arg_matches(&matches)
    }

    #[test]
    fn legacy_arguments() {
        assert!(parse(&[]).unwrap().wants_gui());
        let cli = parse(&["--offset", "-2.5", "--layers", "0,1", "a.ass"]).unwrap();
        assert!(!cli.wants_gui());
        assert_eq!(cli.adjust.offset, Some(-2.5));
        assert_eq!(cli.adjust.inputs, [PathBuf::from("a.ass")]);
        assert_eq!(parse(&["-t", "3"]).unwrap().adjust.offset, Some(3.0));
        assert!(parse(&["-t", "3", "-r"]).unwrap().adjust.recursive);
        assert!(parse(&["-r"]).is_err(), "-r 需要 --offset");
        assert!(matches!(
            parse(&["convert", "--recursive"]).unwrap().command,
            Some(Command::Convert { recursive: true, .. })
        ));
    }

    #[test]
    fn subcommands() {
        assert!(matches!(
            parse(&["fps", "--from", "23.976", "--to", "25", "a.srt"])
                .unwrap()
                .command,
            Some(Command::Fps { .. })
        ));
        assert!(parse(&["gui"]).unwrap().wants_gui());
        assert!(parse(&["--layers", "0"]).is_err(), "--layers 需要 --offset");
        assert!(parse(&["a.ass"]).is_err(), "文件参数需要 --offset");
    }

    #[test]
    fn paths_are_shown_relative_to_cwd() {
        let cwd = Path::new("/subs");
        assert_eq!(relative_to(Path::new("/subs/a.ass"), Some(cwd)), Path::new("a.ass"));
        assert_eq!(
            relative_to(Path::new("/other/a.ass"), Some(cwd)),
            Path::new("/other/a.ass")
        );
        assert_eq!(relative_to(Path::new("a.ass"), Some(cwd)), Path::new("a.ass"));
    }

    #[test]
    fn help_is_localized() {
        command().debug_assert();
        let help = help_text();
        for expected in ["用法: sub-adjust", "命令:", "选项:", "显示帮助", "--offset <SECONDS>"] {
            assert!(help.contains(expected), "缺少 {expected:?}:\n{help}");
        }
        assert!(!help.contains("Print help"));
    }
}
