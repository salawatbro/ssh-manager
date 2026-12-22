//! The tunnels' live state, as the manager last reported it.

use std::collections::HashMap;

use zish_core::model::TunnelId;
use zish_core::tunnel::{State, Status};

/// The last status of every tunnel, by id.
#[derive(Default)]
pub struct Statuses(pub HashMap<TunnelId, Status>);

impl Statuses {
    pub fn get(&self, id: TunnelId) -> Option<&Status> {
        self.0.get(&id)
    }

    /// On, or on its way (starting, reconnecting): the switch shows on.
    pub fn is_on(&self, id: TunnelId) -> bool {
        self.get(id)
            .is_some_and(|s| matches!(s.state, State::Running | State::Starting | State::Retrying))
    }

    pub fn needs_attention(&self, id: TunnelId) -> bool {
        self.get(id).is_some_and(|s| s.state == State::Error)
    }
}
