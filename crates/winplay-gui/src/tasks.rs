//! Ponte entre o core (síncrono) e as views: o trabalho roda no executor de background
//! e o progresso e o resultado voltam para a view pelo contexto assíncrono.

use gpui::Context;

/// Roda `work` fora da thread de UI. Cada linha de progresso chega em `on_line` e o
/// resultado em `on_done`, ambos na thread de UI (a view é notificada depois de cada um).
pub fn spawn_job<V, T>(
    cx: &mut Context<V>,
    work: impl FnOnce(&dyn Fn(&str)) -> T + Send + 'static,
    on_line: impl Fn(&mut V, String, &mut Context<V>) + 'static,
    on_done: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) where
    V: 'static,
    T: Send + 'static,
{
    let (tx, rx) = async_channel::unbounded::<String>();
    let job = cx.background_executor().spawn(async move {
        work(&|line| {
            let _ = tx.try_send(line.to_string());
        })
    });
    cx.spawn(async move |this, cx| {
        while let Ok(line) = rx.recv().await {
            let alive = this.update(cx, |view, cx| {
                on_line(view, line, cx);
                cx.notify();
            });
            if alive.is_err() {
                return;
            }
        }
        let result = job.await;
        let _ = this.update(cx, |view, cx| {
            on_done(view, result, cx);
            cx.notify();
        });
    })
    .detach();
}
