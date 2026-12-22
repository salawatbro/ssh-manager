//! The server being looked at: one at a time, and only while its panel is on
//! screen, because looking keeps a connection open.

use gpui::{Context, Task};
use zish_core::inspect::{InspectError, Snapshot};
use zish_core::model::ServerId;
use zish_core::ssh::ConnectError;

use super::AppState;

pub struct Inspected {
    pub server: ServerId,
    /// `None` until the first look is back.
    pub latest: Option<Snapshot>,
    /// Why there is nothing more to come.
    pub error: Option<InspectError>,
    /// Dropping it hangs up.
    _task: Option<Task<()>>,
}

impl Inspected {
    /// A server as it was seen once.
    pub fn seen(server: ServerId, latest: Snapshot) -> Self {
        Self {
            server,
            latest: Some(latest),
            error: None,
            _task: None,
        }
    }
}

impl AppState {
    /// Logs in to a server and looks at it every few seconds.
    pub fn inspect(&mut self, id: ServerId, cx: &mut Context<Self>) {
        let Some(server) = self.data.server(id).cloned() else {
            return;
        };
        let mut looks = self.manager.inspect(server);
        let task = cx.spawn(async move |this, cx| {
            while let Some(look) = looks.recv().await {
                if this.update(cx, |this, cx| this.saw(look, cx)).is_err() {
                    break;
                }
            }
        });
        self.inspected = Some(Inspected {
            server: id,
            latest: None,
            error: None,
            _task: Some(task),
        });
        cx.notify();
    }

    pub fn stop_inspecting(&mut self, cx: &mut Context<Self>) {
        if self.inspected.take().is_some() {
            cx.notify();
        }
    }

    /// What is known about a server, if it is the one being looked at.
    pub fn inspected(&self, id: ServerId) -> Option<&Inspected> {
        self.inspected.as_ref().filter(|i| i.server == id)
    }

    fn saw(&mut self, look: Result<Snapshot, InspectError>, cx: &mut Context<Self>) {
        if let Err(InspectError::Connect(ConnectError::HostKey(key))) = &look {
            self.ask_about_key((**key).clone(), cx);
        }
        let Some(inspected) = &mut self.inspected else {
            return;
        };
        match look {
            Ok(snapshot) => inspected.latest = Some(snapshot),
            // Old numbers would read as the present.
            Err(e) => (inspected.latest, inspected.error) = (None, Some(e)),
        }
        cx.notify();
    }
}
