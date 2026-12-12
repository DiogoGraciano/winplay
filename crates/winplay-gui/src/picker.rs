//! Seletor nativo de arquivos e pastas (XDG Desktop Portal via GPUI, com fallback para zenity/kdialog).

use std::path::PathBuf;
use std::process::Command;

use gpui::{Context, PathPromptOptions, Window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickKind {
    IsoFile,
    Directory,
}

/// Abre o gerenciador de arquivos nativo sem bloquear a thread de UI.
///
/// Usa o portal XDG pela própria GPUI (`prompt_for_paths`) e, se o ambiente não tiver
/// `xdg-desktop-portal`, tenta `zenity` ou `kdialog` como alternativa.
pub fn pick_path<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    kind: PickKind,
    title: &'static str,
    on_selected: impl FnOnce(&mut V, PathBuf, &mut Window, &mut Context<V>) + 'static,
    on_error: impl FnOnce(&mut V, String, &mut Context<V>) + 'static,
) {
    let rx = cx.prompt_for_paths(PathPromptOptions {
        files: kind == PickKind::IsoFile,
        directories: kind == PickKind::Directory,
        multiple: false,
        prompt: Some(title.into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        let portal = rx.await;
        match portal {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update_in(cx, |view, window, cx| {
                        on_selected(view, path, window, cx);
                        cx.notify();
                    });
                }
                return;
            }
            Ok(Ok(None)) => return,
            Ok(Err(_)) | Err(_) => {}
        }

        let fallback = cx
            .background_executor()
            .spawn(async move { fallback_dialog(kind, title) })
            .await;

        match fallback {
            Ok(Some(path)) => {
                let _ = this.update_in(cx, |view, window, cx| {
                    on_selected(view, path, window, cx);
                    cx.notify();
                });
            }
            Ok(None) => {}
            Err(err) => {
                let _ = this.update(cx, |view, cx| {
                    on_error(view, err, cx);
                    cx.notify();
                });
            }
        }
    })
    .detach();
}

fn fallback_dialog(kind: PickKind, title: &str) -> Result<Option<PathBuf>, String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let zenity = match kind {
        PickKind::IsoFile => Command::new("zenity")
            .args([
                "--file-selection",
                "--title",
                title,
                "--file-filter=Imagens ISO (*.iso) | *.iso *.ISO",
                "--file-filter=Todos os arquivos | *",
            ])
            .output(),
        PickKind::Directory => Command::new("zenity")
            .args(["--file-selection", "--directory", "--title", title])
            .output(),
    };
    if let Ok(out) = zenity {
        return Ok(parse_output(out.status.success(), &out.stdout));
    }

    let kdialog = match kind {
        PickKind::IsoFile => Command::new("kdialog")
            .args([
                "--title",
                title,
                "--getopenfilename",
                &home,
                "*.iso *.ISO|Imagens ISO",
            ])
            .output(),
        PickKind::Directory => Command::new("kdialog")
            .args(["--title", title, "--getexistingdirectory", &home])
            .output(),
    };
    if let Ok(out) = kdialog {
        return Ok(parse_output(out.status.success(), &out.stdout));
    }

    Err(
        "não foi possível abrir o seletor de arquivos (instale xdg-desktop-portal, zenity ou kdialog, ou digite o caminho)"
            .into(),
    )
}

fn parse_output(ok: bool, stdout: &[u8]) -> Option<PathBuf> {
    if !ok {
        return None;
    }
    let text = String::from_utf8_lossy(stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dialog_stdout() {
        assert_eq!(
            parse_output(true, b"/home/u/Downloads/Win11.iso\n"),
            Some(PathBuf::from("/home/u/Downloads/Win11.iso"))
        );
        assert_eq!(parse_output(false, b"/x\n"), None);
        assert_eq!(parse_output(true, b"  \n"), None);
    }
}
