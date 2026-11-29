//! Side effects, and the runner that carries them out.

use std::io;
use std::ops::ControlFlow;
use std::sync::mpsc::Sender;

use rxv_core::{Arxiv, Query};

use crate::update::Msg;

/// Work for the runner. Replies come back as [`Msg`]s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Fetch the papers for `query`; reply with [`Msg::Listed`].
    Fetch(u64, Query),
    Quit,
}

/// Where messages for [`crate::update::update`] go. A terminal read error ends the browser.
pub type Inbox = Sender<io::Result<Msg>>;

pub struct Runtime {
    inbox: Inbox,
    arxiv: Arxiv,
}

impl Runtime {
    pub fn new(inbox: Inbox) -> Self {
        Self {
            inbox,
            arxiv: Arxiv::new(),
        }
    }

    /// Carries out `effect`; [`ControlFlow::Break`] means quit.
    pub fn run(&mut self, effect: Effect) -> ControlFlow<()> {
        match effect {
            Effect::Fetch(seq, query) => {
                let result = self.arxiv.list(&query);
                let _ = self.inbox.send(Ok(Msg::Listed { seq, result }));
            }
            Effect::Quit => return ControlFlow::Break(()),
        }
        ControlFlow::Continue(())
    }
}
