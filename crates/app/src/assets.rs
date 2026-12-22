//! The app's assets: our own icons (`zish/…`, generated from
//! [`crate::ui::icons`]) over gpui-component's bundled ones (`icons/…`).

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

use crate::ui::icons;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(svg) = icons::svg_for(path) {
            return Ok(Some(Cow::Owned(svg.into_bytes())));
        }
        gpui_kit_assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit_assets::Assets.list(path)
    }
}
