use zish_core::model::GroupId;

/// What the main column shows: a sidebar item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    AllTunnels,
    NeedsAttention,
    Group(GroupId),
    Servers,
}
