//! Import Servers: the servers of an ssh configuration, to pick from.

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, FontWeight, PathPromptOptions, Task, Window, div,
    px,
};
use gpui_component::checkbox::Checkbox;
use gpui_component::{Disableable as _, WindowExt as _, h_flex};
use zish_core::ssh_config::Remark;

use super::form::{error_line, footer, sheet, show, title};
use crate::state::{AppState, Import, ImportRow};
use crate::ui::components::{
    button, card, card_row, link_button, sub, submit_button, tile, two_lines,
};
use crate::ui::palette::{Palette, hex, palette};

pub struct ImportSheet {
    state: Entity<AppState>,
    /// `None` when the file could not be read.
    import: Option<Import>,
    error: Option<String>,
    choosing: Option<Task<()>>,
}

pub fn open(state: Entity<AppState>, window: &mut Window, cx: &mut App) {
    let sheet = cx.new(|cx| {
        let mut sheet = ImportSheet {
            state,
            import: None,
            error: None,
            choosing: None,
        };
        sheet.read(None, cx);
        sheet
    });
    show(sheet, 480., |_| {}, window, cx);
}

impl ImportSheet {
    fn read(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        match self.state.read(cx).read_ssh_config(path) {
            Ok(import) => (self.import, self.error) = (Some(import), None),
            Err(e) => (self.import, self.error) = (None, Some(e.to_string())),
        }
        cx.notify();
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        self.choosing = Some(cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = this.update(cx, |this, cx| this.read(Some(path), cx));
            }
        }));
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(import) = &self.import else {
            return;
        };
        match self
            .state
            .update(cx, |s, cx| s.import_servers(import, cx).map(|_| ()))
        {
            Ok(()) => window.close_dialog(cx),
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    fn row(
        &self,
        p: &'static Palette,
        import: &Import,
        i: usize,
        cx: &Context<Self>,
    ) -> AnyElement {
        let row = &import.rows[i];
        let s = &row.server;
        let open = row.can_be_picked();
        let via = row.through.map(|t| import.rows[t].server.name.as_str());
        let port = match s.port {
            22 => String::new(),
            port => format!(":{port}"),
        };
        let mut address = format!("{}@{}{port}", s.user, s.host);
        if let Some(via) = via {
            address.push_str(&format!(" · through {via}"));
        }
        card_row(p, i == 0)
            .id(ElementId::named_usize("import", i))
            .min_h(px(52.))
            .py(px(6.))
            .child(
                Checkbox::new(ElementId::named_usize("import-pick", i))
                    .checked(row.picked)
                    .disabled(!open),
            )
            .child(
                div()
                    .when(!open, |d| d.opacity(0.6))
                    .child(tile(s.icon, s.color, 26.)),
            )
            .child(
                two_lines(
                    div().truncate().child(s.name.clone()),
                    sub(p, address).truncate(),
                )
                .when(!open, |d| d.text_color(hex(p.disabled_text))),
            )
            .children(remark(row).map(|text| sub(p, text).flex_none()))
            .when(open, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(import) = &mut this.import {
                            import.toggle(i);
                            cx.notify();
                        }
                    }))
            })
            .into_any_element()
    }
}

/// Why a server cannot be picked, or was not picked for the user.
fn remark(row: &ImportRow) -> Option<&'static str> {
    if row.saved.is_some() {
        return Some("Already in Zish");
    }
    Some(match row.remark? {
        Remark::Git => "Only for Git",
        Remark::ProxyCommand => "Needs a ProxyCommand",
        Remark::Loop => "Its jump hosts loop",
    })
}

impl Render for ImportSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let rows = self.import.as_ref().map_or(0, |i| i.rows.len());
        let picked = self.import.as_ref().map_or(0, Import::picked);
        let file = match &self.import {
            Some(i) => i.file.as_str(),
            None => "an ssh configuration",
        };
        let found = match rows {
            0 => "No servers found".to_string(),
            1 => "1 server found".to_string(),
            n => format!("{n} servers found"),
        };
        let mut body = vec![
            h_flex()
                .pl(px(12.))
                .pr(px(12.))
                .pt(px(8.))
                .pb(px(5.))
                .child(sub(p, found).flex_1().font_weight(FontWeight::SEMIBOLD))
                .child(link_button(
                    p,
                    "other-file",
                    "Choose Another File…",
                    cx.listener(|this, _, window, cx| this.choose_file(window, cx)),
                ))
                .into_any_element(),
        ];
        if let Some(import) = self.import.as_ref().filter(|_| rows > 0) {
            body.push(
                card(p)
                    .children((0..rows).map(|i| self.row(p, import, i, cx)))
                    .into_any_element(),
            );
        }
        body.extend(error_line(p, self.error.as_deref()));

        let action = match picked {
            0 => "Import".to_string(),
            1 => "Import 1 Server".to_string(),
            n => format!("Import {n} Servers"),
        };
        let foot = footer(Vec::new())
            .child(button(p, "cancel", "Cancel", |_, window, cx| {
                window.close_dialog(cx);
            }))
            .child(submit_button(
                p,
                "import",
                action,
                picked > 0,
                cx.listener(|this, _, window, cx| this.import(window, cx)),
            ));
        let note = format!("Zish copies these servers from {file} and never changes that file.");
        sheet(p, title(p, "Import Servers", note), body, foot, window)
    }
}
