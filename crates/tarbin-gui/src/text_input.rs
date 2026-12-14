use crate::theme::{self, color};
use gpui::{
    div, px, Context, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, SharedString, Styled, Window,
};

pub struct TextInput {
    pub focus_handle: FocusHandle,
    pub value: String,
    pub placeholder: SharedString,
    pub monospace: bool,
    cursor: usize,
}

impl TextInput {
    pub fn new(cx: &mut Context<Self>, placeholder: impl Into<SharedString>, monospace: bool) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            value: String::new(),
            placeholder: placeholder.into(),
            monospace,
            cursor: 0,
        }
    }

    pub fn set_value(&mut self, value: impl Into<String>, cx: &mut Context<Self>) {
        self.value = value.into();
        self.cursor = self.value.len();
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.value
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mods = &event.keystroke.modifiers;

        if mods.control && key == "v" {
            if let Some(item) = cx.read_from_clipboard() {
                if let Some(text) = item.text() {
                    let clean: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
                    self.value.insert_str(self.cursor, &clean);
                    self.cursor += clean.len();
                    cx.notify();
                }
            }
            return;
        }

        if mods.control && key == "a" {
            self.cursor = self.value.len();
            cx.notify();
            return;
        }

        match key {
            "backspace" => {
                if self.cursor > 0 {
                    let prev = self.value[..self.cursor]
                        .char_indices()
                        .next_back()
                        .map(|(idx, _)| idx)
                        .unwrap_or(0);
                    self.value.drain(prev..self.cursor);
                    self.cursor = prev;
                    cx.notify();
                }
            }
            "delete" => {
                if self.cursor < self.value.len() {
                    let next = self.value[self.cursor..]
                        .char_indices()
                        .nth(1)
                        .map(|(idx, _)| self.cursor + idx)
                        .unwrap_or(self.value.len());
                    self.value.drain(self.cursor..next);
                    cx.notify();
                }
            }
            "left" => {
                if self.cursor > 0 {
                    self.cursor = self.value[..self.cursor]
                        .char_indices()
                        .next_back()
                        .map(|(idx, _)| idx)
                        .unwrap_or(0);
                    cx.notify();
                }
            }
            "right" => {
                if self.cursor < self.value.len() {
                    self.cursor = self.value[self.cursor..]
                        .char_indices()
                        .nth(1)
                        .map(|(idx, _)| self.cursor + idx)
                        .unwrap_or(self.value.len());
                    cx.notify();
                }
            }
            "home" => {
                self.cursor = 0;
                cx.notify();
            }
            "end" => {
                self.cursor = self.value.len();
                cx.notify();
            }
            _ => {
                if !mods.control && !mods.alt && !mods.platform {
                    if let Some(ref ch) = event.keystroke.key_char {
                        self.value.insert_str(self.cursor, ch);
                        self.cursor += ch.len();
                        cx.notify();
                    }
                }
            }
        }
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_focused = self.focus_handle.is_focused(window);
        let border_color = if is_focused {
            color(theme::ACCENT)
        } else {
            color(theme::BORDER)
        };

        let display = if self.value.is_empty() {
            div()
                .text_color(color(theme::TEXT_DIM))
                .child(self.placeholder.clone())
        } else if is_focused {
            let before = self.value[..self.cursor].to_string();
            let after = self.value[self.cursor..].to_string();
            div()
                .flex()
                .items_center()
                .text_color(color(theme::TEXT_PRIMARY))
                .child(before)
                .child(div().w(px(1.5)).h(px(14.0)).bg(color(theme::ACCENT)))
                .child(after)
        } else {
            div()
                .text_color(color(theme::TEXT_PRIMARY))
                .child(self.value.clone())
        };

        let mut container = div()
            .id("text-input")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }),
            )
            .w_full()
            .h(px(34.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .bg(color(theme::BG_INPUT))
            .border_1()
            .border_color(border_color)
            .rounded(theme::radius_sm())
            .text_size(px(13.0))
            .overflow_hidden();

        if self.monospace {
            container = container.font_family("monospace");
        }

        container.child(display)
    }
}
