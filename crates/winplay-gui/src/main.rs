//! `winplay-gui`: interface gráfica do winplay (spec, seção 5.1).

mod app;
mod confirm;
mod disks;
mod doctor_view;
mod env;
mod form;
mod games_view;
mod home_view;
mod i18n;
mod install_view;
mod picker;
mod presets;
#[cfg(test)]
mod screenshots;
mod tasks;
#[cfg(test)]
mod test_plans;
mod theme;
mod ui;
mod wizard;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui_component::Root;

use crate::app::{AppView, Screen};
use crate::i18n::t;

static WINDOW_FAILED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    assistente: bool,
    config: Option<PathBuf>,
    help: bool,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--assistente" => out.assistente = true,
            "--config" => {
                let path = it
                    .next()
                    .ok_or_else(|| t("cli.config_missing").to_string())?;
                out.config = Some(PathBuf::from(path));
            }
            "-h" | "--help" => out.help = true,
            other => return Err(format!("{}: {other}", t("cli.unknown_arg"))),
        }
    }
    Ok(out)
}

fn main() -> ExitCode {
    if rustix::process::geteuid().is_root() {
        eprintln!("{}", t("root.refuse"));
        return ExitCode::from(2);
    }
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("winplay-gui: {e}");
            return ExitCode::from(2);
        }
    };
    if args.help {
        println!("{}", t("cli.usage"));
        return ExitCode::SUCCESS;
    }
    if let Some(path) = args.config {
        env::set_config_path(path);
    }
    let start = if args.assistente {
        Screen::Wizard
    } else {
        Screen::Home
    };

    // Sem Vulkan ou sem display a GPUI aborta com pânico: troca o pânico por uma mensagem clara.
    let outcome = catch_unwind(AssertUnwindSafe(|| run(start)));
    if outcome.is_err() || WINDOW_FAILED.load(Ordering::SeqCst) {
        eprintln!("{}", t("window.failed"));
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn run(start: Screen) {
    gpui_platform::application()
        .with_assets(theme::WinplayAssets)
        .run(move |cx| {
            gpui_component::init(cx);
            theme::init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1160.), px(780.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(t("app.title").into()),
                    ..Default::default()
                }),
                app_id: Some("winplay".into()),
                ..Default::default()
            };
            let opened = cx.open_window(options, move |window, cx| {
                let view = cx.new(|cx| AppView::new(start, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            });
            if opened.is_err() {
                WINDOW_FAILED.store(true, Ordering::SeqCst);
                cx.quit();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_flags() {
        assert_eq!(args(&[]).expect("vazio"), Args::default());
        let a = args(&["--assistente", "--config", "/x/w.yaml"]).expect("flags");
        assert!(a.assistente);
        assert_eq!(a.config, Some(PathBuf::from("/x/w.yaml")));
        assert!(args(&["--config"]).is_err());
        assert!(args(&["--nope"]).is_err());
    }
}
