// SPDX-License-Identifier: MIT OR Apache-2.0
//! The AI assistant in the window: the suite's shared chat (`nodalia-assistant`, from
//! nodalia-design `packages/assistant`) at the right edge, its button in the title bar, its page
//! in Preferences and the person's own agents over MCP.
//!
//! What it can do with the documents is in the library ([`circuito_app::agent`]); what needs the
//! window, which is the picture of what is on screen, is here and in [`picture`].

mod picture;

use std::sync::Arc;

use circuito_app::agent::{Hands, State};
use circuito_app::i18n::{self, tr};
use egui::{pos2, Context, Rect, Ui, UiBuilder};
use nodalia_assistant::{Assistant, Host, Lang, ToolOutput, ToolSpec};
use nodalia_theme::engineering::{home_look, layout, preferences::Cx, Look};
use serde_json::Value;

use crate::app::{App, Overlay};

/// The program's name for the assistant's settings and for MCP.
const APP: &str = "circuito";
/// The title bar's button, as tall as the bar's own.
const BUTTON: f32 = 30.0;

/// The window's assistant and what it keeps between frames.
pub struct Runtime {
    pub assistant: Option<Assistant>,
    state: State,
    shot: Option<picture::Shot>,
    /// Where the work is drawn: the window without its title bar and without the chat.
    content: Rect,
}

impl Runtime {
    /// The assistant with the person's saved choices, reachable by their agents if they allow it.
    pub fn new(ctx: &Context) -> Runtime {
        let waker = ctx.clone();
        let assistant = Assistant::for_app(APP, Arc::new(move || paint_soon(&waker)))
            .reachable_as(APP, env!("CARGO_PKG_VERSION"));
        Runtime {
            assistant: Some(assistant),
            state: State::default(),
            shot: None,
            content: Rect::NOTHING,
        }
    }

    /// Whether the window offers the chat: the person did not turn it off.
    fn offered(&self) -> bool {
        self.assistant.as_ref().is_some_and(|a| a.settings.enabled)
    }

    /// Whether the chat is on screen.
    fn open(&self) -> bool {
        self.offered() && self.assistant.as_ref().is_some_and(|a| a.open)
    }
}

/// Paints even while the window is hidden, which is when an agent works alone.
pub fn paint_soon(ctx: &Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
    ctx.request_repaint();
}

/// The language the component speaks.
fn lang() -> Lang {
    Lang::from_code(i18n::code())
}

impl App {
    /// Opens or closes the chat, or shows the page that turns it on when it is off.
    pub fn toggle_assistant(&mut self) {
        if !self.ai.offered() {
            self.assistant_preferences();
        } else if let Some(a) = &mut self.ai.assistant {
            a.open = !a.open;
        }
    }

    fn assistant_preferences(&mut self) {
        crate::prefs::go_to(self.context(), "assistant");
        self.overlay = Overlay::Preferences;
    }

    /// Runs `f` with the assistant and its hands on the app. The assistant lives in the app and
    /// its host borrows the app, so it is taken out for the duration.
    fn with_assistant<R>(
        &mut self,
        ctx: &Context,
        f: impl FnOnce(&mut Assistant, &mut dyn Host) -> R,
    ) -> Option<R> {
        let mut assistant = self.ai.assistant.take()?;
        assistant.lang = lang();
        let waker = ctx.clone();
        let mut window = Window {
            hands: Hands {
                ws: &mut self.ws,
                state: &mut self.ai.state,
                wake: Arc::new(move || paint_soon(&waker)),
                now: ctx.input(|i| i.time),
            },
            shot: &mut self.ai.shot,
            content: self.ai.content,
            ctx,
        };
        let result = f(&mut assistant, &mut window);
        self.ai.assistant = Some(assistant);
        // What was made or shown is not left under Home.
        if self.ai.state.take_shown() {
            self.home = false;
        }
        Some(result)
    }

    /// Once a frame: runs the model's pending calls, moves its answer along and answers the
    /// person's own agents.
    pub fn assistant_tick(&mut self, ctx: &Context) {
        if self
            .with_assistant(ctx, |a, host| a.poll(host))
            .unwrap_or(false)
        {
            paint_soon(ctx);
        }
    }

    /// The title bar's button, which opens and closes the chat.
    pub fn assistant_button(&mut self, ui: &mut Ui, look: &Look) {
        if !self.ai.offered() {
            return;
        }
        let Some(a) = &mut self.ai.assistant else {
            return;
        };
        a.lang = lang();
        let label = a.lang.t("Assistant");
        nodalia_assistant::ui::button_sized(ui, &home_look(look), a, BUTTON)
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    }

    /// The chat, an island at the right edge beside whatever the window shows. Returns the part
    /// of `full` that is left for it, whose title bar ends at `top`.
    pub fn assistant_panel(&mut self, ui: &mut Ui, look: &Look, full: Rect, top: f32) -> Rect {
        let mut rest = full;
        if self.ai.open() {
            let gap = layout::GAP;
            let room = Rect::from_min_max(
                pos2(full.right() - gap - nodalia_assistant::ui::PANEL_WIDTH, top),
                pos2(full.right() - gap, full.bottom() - gap),
            );
            let ctx = ui.ctx().clone();
            let out = ui
                .scope_builder(UiBuilder::new().max_rect(room).id_salt("assistant"), |ui| {
                    self.with_assistant(&ctx, |a, host| {
                        nodalia_assistant::ui::panel(ui, &home_look(look), a, host)
                    })
                })
                .inner;
            if out.is_some_and(|o| o.open_preferences) {
                self.assistant_preferences();
            }
            rest.set_right(room.left());
        }
        self.ai.content = rest.with_min_y(top);
        rest
    }
}

/// The assistant's page of Preferences.
pub fn preferences(ui: &mut Ui, cx: &Cx, look: &Look, assistant: &mut Option<Assistant>) {
    let words = format!(
        "{} {}",
        tr("AI provider, model and API key"),
        tr("Your own agents over MCP")
    );
    cx.block(ui, &words, |ui| match assistant {
        Some(a) => {
            a.lang = lang();
            nodalia_assistant::ui::preferences_page(ui, &home_look(look), a, circuito_app::NAME);
        }
        None => {
            ui.label(tr("The assistant is not available here."));
        }
    });
}

/// The open documents and the window they are shown in.
struct Window<'a> {
    hands: Hands<'a>,
    shot: &'a mut Option<picture::Shot>,
    content: Rect,
    ctx: &'a Context,
}

impl Host for Window<'_> {
    fn app_name(&self) -> &str {
        self.hands.app_name()
    }

    fn guide(&self) -> String {
        self.hands.guide()
    }

    fn context(&mut self) -> Result<Value, String> {
        self.hands.context()
    }

    fn tools(&self) -> Vec<ToolSpec> {
        self.hands.tools()
    }

    fn ready(&mut self, tool: &str, input: &Value) -> bool {
        match tool {
            "view" => picture::ready(&mut self.hands, self.shot, self.ctx, input),
            _ => self.hands.ready(tool, input),
        }
    }

    fn call(&mut self, tool: &str, input: &Value) -> Result<Value, String> {
        self.hands.call(tool, input)
    }

    fn call_rich(&mut self, tool: &str, input: &Value) -> Result<ToolOutput, String> {
        match tool {
            "view" => picture::take(self.shot, self.content, self.ctx.pixels_per_point(), input),
            _ => self.call(tool, input).map(ToolOutput::from),
        }
    }

    fn review(&mut self) -> Option<String> {
        self.hands.review()
    }

    fn describe(&self, tool: &str, input: &Value) -> Option<String> {
        self.hands.describe(tool, input)
    }

    fn suggestions(&self, lang: Lang) -> Vec<String> {
        self.hands.suggestions(lang)
    }

    fn undo_depth(&mut self) -> usize {
        self.hands.undo_depth()
    }

    fn undo(&mut self, steps: usize) -> Result<(), String> {
        self.hands.undo(steps)
    }
}
