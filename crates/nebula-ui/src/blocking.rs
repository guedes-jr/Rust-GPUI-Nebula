//! Trabalho que bloqueia (disco, rede, esperar o navegador) numa thread
//! própria, sem prender a interface nem as threads do executor do GPUI.

use std::{
    sync::mpsc::{self, TryRecvError},
    time::Duration,
};

use anyhow::Result;
use gpui_kit::{BackgroundExecutor, Context};

use crate::workspace::Workspace;

/// Quanto esperar entre uma olhada e outra no resultado.
const POLL: Duration = Duration::from_millis(100);

/// Roda `work` numa thread nova e espera o resultado. `None` se a thread
/// morreu sem responder (pânico).
pub(crate) async fn unblock<T: Send + 'static>(
    executor: BackgroundExecutor,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("nebula-worker".into())
        .spawn(move || {
            sender.send(work()).ok();
        })
        .ok()?;
    loop {
        match receiver.try_recv() {
            Ok(value) => return Some(value),
            Err(TryRecvError::Disconnected) => return None,
            Err(TryRecvError::Empty) => executor.timer(POLL).await,
        }
    }
}

impl Workspace {
    /// Roda `work` numa thread à parte e entrega o resultado a `done`.
    pub(crate) fn background<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>, &mut Context<Self>) + 'static,
    ) {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = unblock(executor, work)
                .await
                .unwrap_or_else(|| Err(anyhow::anyhow!("erro interno")));
            this.update(cx, |this, cx| {
                done(this, result, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
