// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the AI assistant can do in Circuito: one set of tools over the open documents, for the
//! chat in the window and, when the person allows it, for their own agents over MCP.
//!
//! [`Hands`] does everything that needs no window, so it is tested without one; the window adds
//! the picture of what is on screen. Every change is on screen and is one step the person can
//! undo. Nothing here reads or writes a file.

mod board;
mod circuit;
mod input;
mod plc;
mod schema;
mod show;
mod simulation;
#[cfg(test)]
mod tests;

use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use circuito_core::schematic::Schematic;
use circuito_pcb::board::Board;
use nodalia_assistant::{Host, Lang, ToolSpec};
use serde_json::{json, Value};

use crate::i18n::{tr, trf};
use crate::workspace::{Open, RunState, Which, Workspace};
use input::add;

/// The steps kept to take back.
const HISTORY: usize = 200;
/// How long a call waits for the simulator before it says how it goes: a program outside gives up
/// on a tool that takes two minutes.
const PATIENCE: Duration = Duration::from_secs(90);
/// A call nobody asked about for this long was given up.
const FORGOTTEN: Duration = Duration::from_secs(20);

/// Wakes the window, from any thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// What a document holds, to know whether it is as a step left it.
#[derive(Clone)]
enum Content {
    Drawing(Box<Schematic>),
    Board(Arc<Board>),
    Deck,
}

impl Content {
    fn of(doc: &Open) -> Content {
        match (&doc.circuit.schematic, &doc.circuit.board) {
            (_, Some(b)) => Content::Board(b.clone()),
            (Some(s), None) => Content::Drawing(Box::new(s.clone())),
            (None, None) => Content::Deck,
        }
    }

    /// Whether they are the same but for the copper of the pours, which the window lays by itself.
    fn same(&self, other: &Content) -> bool {
        match (self, other) {
            (Content::Drawing(a), Content::Drawing(b)) => a == b,
            (Content::Board(a), Content::Board(b)) => {
                Arc::ptr_eq(a, b) || board::drawn(a) == board::drawn(b)
            }
            (Content::Deck, Content::Deck) => true,
            _ => false,
        }
    }
}

/// One change, to take back.
struct Step {
    doc: u64,
    after: Content,
    /// The document it opened came after this one.
    opened: Option<Option<u64>>,
}

/// What a worker thread made.
enum Made {
    Answer(Value),
    Routed(Box<board::Routed>),
}

/// Work off the window's thread for one call, which is made when it ends.
struct Job {
    key: String,
    rx: Receiver<Result<Made, String>>,
    done: Option<Result<Made, String>>,
    asked: Instant,
}

impl Job {
    fn start(
        key: String,
        wake: &Wake,
        work: impl FnOnce() -> Result<Made, String> + Send + 'static,
    ) -> Job {
        let (tx, rx) = channel();
        let wake = wake.clone();
        let spawned = std::thread::Builder::new()
            .name("assistant-work".into())
            .spawn(move || {
                let _ = tx.send(work());
                wake();
            });
        Job {
            key,
            rx,
            done: spawned
                .is_err()
                .then(|| Err("there is no thread to do it".to_owned())),
            asked: Instant::now(),
        }
    }

    fn finished(&mut self) -> bool {
        self.asked = Instant::now();
        if self.done.is_none() {
            self.done = match self.rx.try_recv() {
                Ok(done) => Some(done),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err("the work stopped unexpectedly".to_owned()))
                }
            };
        }
        self.done.is_some()
    }
}

/// Since when a call waits for the simulator, and when it was last asked about.
struct Waiting {
    key: String,
    since: Instant,
    asked: Instant,
}

/// What the assistant keeps between one call and the next.
#[derive(Default)]
pub struct State {
    history: Vec<Step>,
    /// The steps that fell off the start of the history.
    dropped: usize,
    job: Option<Job>,
    waiting: Option<Waiting>,
    /// Something was put on screen, so Home should not cover it.
    shown: bool,
}

impl State {
    /// Whether a call put something on screen since this was last asked.
    pub fn take_shown(&mut self) -> bool {
        std::mem::take(&mut self.shown)
    }
}

/// The open documents as the assistant works on them.
pub struct Hands<'a> {
    pub ws: &'a mut Workspace,
    pub state: &'a mut State,
    pub wake: Wake,
    /// The window's clock, for the code the person is typing.
    pub now: f64,
}

fn key_of(tool: &str, input: &Value) -> String {
    format!("{tool} {input}")
}

impl Hands<'_> {
    /// Takes in what the person has just typed and works out what follows from it.
    fn settle(&mut self) {
        if let Some(doc) = self.ws.active_mut() {
            doc.script_settle(self.now, true);
            doc.refresh();
        }
    }

    /// Puts on screen what a call to `show_document` or `view` asks for.
    ///
    /// # Errors
    /// There is no such document, part, sheet, analysis or signal.
    pub fn show(&mut self, input: &Value) -> Result<(), String> {
        self.settle();
        show::show(self.ws, input)?;
        self.state.shown = true;
        Ok(())
    }

    /// Whether everything on screen has been worked out: nothing runs that would change it.
    pub fn settled(&self) -> bool {
        !self.ws.busy()
            && self.ws.active().is_none_or(|d| {
                !d.fill_busy && !d.drc_busy && (d.is_board() || d.derived_rev == d.rev)
            })
    }

    /// Runs a tool that changes a document or opens one, and keeps the step to take it back.
    fn change(
        &mut self,
        f: impl FnOnce(&mut Workspace) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let before: Vec<u64> = self.ws.docs().iter().map(|d| d.id).collect();
        let was = self.ws.active().map(|d| (d.id, Content::of(d)));
        let value = f(self.ws)?;
        let Some(doc) = self.ws.active() else {
            return Ok(value);
        };
        self.state.shown = true;
        let after = Content::of(doc);
        let step = if !before.contains(&doc.id) {
            Some(Step {
                doc: doc.id,
                after,
                opened: Some(was.map(|(id, _)| id)),
            })
        } else if was.is_some_and(|(id, c)| id == doc.id && c.same(&after)) {
            None
        } else {
            Some(Step {
                doc: doc.id,
                after,
                opened: None,
            })
        };
        if let Some(step) = step {
            self.state.history.push(step);
            if self.state.history.len() > HISTORY {
                self.state.history.remove(0);
                self.state.dropped += 1;
            }
        }
        Ok(value)
    }

    /// Takes back one step. False, with nothing changed, when the person has worked on it since.
    fn take_back(&mut self, step: &Step) -> bool {
        let Some(i) = self.ws.docs().iter().position(|d| d.id == step.doc) else {
            // The person closed it: there is nothing left of the step.
            return true;
        };
        let Some(doc) = self.ws.docs_mut().get_mut(i) else {
            return false;
        };
        if !Content::of(doc).same(&step.after) {
            return false;
        }
        if let Some(previous) = step.opened {
            if doc.circuit.path.is_some() {
                return false;
            }
            self.ws.close(i);
            let previous = previous.and_then(|p| self.ws.docs().iter().position(|d| d.id == p));
            if let Some(p) = previous {
                self.ws.activate(p);
            }
            self.ws.show_opened();
            return true;
        }
        // Pours the person filled since are steps of their own that change nothing drawn.
        while Content::of(doc).same(&step.after) {
            let undone = if doc.is_board() {
                doc.undo_board()
            } else {
                doc.undo()
            };
            if undone.is_none() {
                return false;
            }
        }
        doc.refresh();
        self.ws.activate(i);
        true
    }

    /// Whether the work for `key` has ended, starting it when it has not been.
    fn working(
        &mut self,
        key: &str,
        work: impl FnOnce(&Workspace) -> Result<Work, String>,
    ) -> bool {
        if let Some(job) = self.state.job.as_mut().filter(|j| j.key == key) {
            let stale = job.asked.elapsed() > FORGOTTEN;
            let finished = job.finished();
            if !stale {
                return finished;
            }
        }
        self.state.job = None;
        // What cannot start is said by the call itself.
        let Ok(work) = work(self.ws) else {
            return true;
        };
        self.state.job = Some(Job::start(key.to_owned(), &self.wake, work));
        false
    }

    /// What the work done off the thread for this call made, or the work itself when nobody asked
    /// whether it was ready.
    fn outcome(
        &mut self,
        key: &str,
        work: impl FnOnce(&Workspace) -> Result<Work, String>,
    ) -> Result<Made, String> {
        match self.state.job.take() {
            Some(Job {
                key: of,
                done: Some(done),
                ..
            }) if of == key => done,
            _ => work(self.ws)?(),
        }
    }

    /// Runs the analyses a call needs and has not got. True when they have ended, when there is
    /// something to say instead, or when it has waited enough.
    fn simulated(&mut self, input: &Value) -> bool {
        let key = key_of("simulation", input);
        let known = self
            .state
            .waiting
            .as_ref()
            .is_some_and(|w| w.key == key && w.asked.elapsed() < FORGOTTEN);
        if !known {
            self.settle();
        }
        let Some(doc) = self.ws.active_mut() else {
            return true;
        };
        let Ok(picked) = simulation::picked(doc, input) else {
            return true;
        };
        if !known {
            // What an edit left to run by itself is run here.
            doc.run_pending = false;
            let now = Instant::now();
            self.state.waiting = Some(Waiting {
                key,
                since: now,
                asked: now,
            });
            if self.ws.run(Which::Unrun).is_err() {
                return true;
            }
        } else if let Some(w) = &mut self.state.waiting {
            w.asked = Instant::now();
        }
        let going = self.ws.active().is_some_and(|d| {
            picked
                .iter()
                .any(|i| d.runs.get(*i).is_some_and(RunState::is_active))
        });
        let long = self
            .state
            .waiting
            .as_ref()
            .is_none_or(|w| w.since.elapsed() > PATIENCE);
        !going || long
    }

    fn open(&self) -> Result<&Open, String> {
        self.ws.active().ok_or_else(|| {
            "nothing is open: draw a circuit with draw_circuit or make a board with make_board"
                .to_owned()
        })
    }
}

type Work = Box<dyn FnOnce() -> Result<Made, String> + Send>;

/// The work of `route_board`.
fn routing(ws: &Workspace, input: &Value) -> Result<Work, String> {
    let work = board::routing(ws.active().ok_or("no board is open")?, input)?;
    Ok(Box::new(move || work().map(|r| Made::Routed(Box::new(r)))))
}

/// The work of `run_plc`.
fn scanning(input: &Value) -> Result<Work, String> {
    let input = input.clone();
    Ok(Box::new(move || plc::run(&input).map(Made::Answer)))
}

impl Host for Hands<'_> {
    fn app_name(&self) -> &str {
        crate::NAME
    }

    fn guide(&self) -> String {
        schema::GUIDE.to_owned()
    }

    fn context(&mut self) -> Result<Value, String> {
        self.settle();
        let active = self.ws.active_index();
        let documents: Vec<Value> = self
            .ws
            .docs()
            .iter()
            .enumerate()
            .map(|(i, d)| {
                json!({"number": i + 1, "name": d.circuit.name(), "kind": show::kind(d),
                       "on_screen": active == Some(i)})
            })
            .collect();
        let mut out = json!({"documents": documents});
        if let Some(doc) = self.ws.active() {
            add(&mut out, "open", circuit::read(doc, &json!({}))?);
            if let Some(picked) = show::picked(doc) {
                add(&mut out, "the_person_selected", json!(picked));
            }
        }
        Ok(out)
    }

    fn tools(&self) -> Vec<ToolSpec> {
        schema::tools()
    }

    fn ready(&mut self, tool: &str, input: &Value) -> bool {
        match tool {
            "simulation" => self.simulated(input),
            "route_board" => self.working(&key_of(tool, input), |ws| routing(ws, input)),
            "run_plc" => self.working(&key_of(tool, input), |_| scanning(input)),
            _ => true,
        }
    }

    fn call(&mut self, tool: &str, input: &Value) -> Result<Value, String> {
        self.settle();
        match tool {
            "library" => Ok(circuit::library()),
            "read_circuit" => circuit::read(self.open()?, input),
            "draw_circuit" => self.change(|ws| circuit::draw(ws, input)),
            "edit_circuit" => self.change(|ws| circuit::edit(ws, input)),
            "open_deck" => self.change(|ws| circuit::deck(ws, input)),
            "simulation" => {
                self.state.waiting = None;
                simulation::read(self.open()?, input)
            }
            "check" => Ok(circuit::check(self.open()?)),
            "make_board" => self.change(|ws| board::make(ws, input)),
            "edit_board" => self.change(|ws| board::edit(ws, input)),
            "route_board" => match self.outcome(&key_of(tool, input), |ws| routing(ws, input))? {
                Made::Routed(done) => self.change(|ws| board::routed(ws, *done)),
                Made::Answer(value) => Ok(value),
            },
            "run_plc" => match self.outcome(&key_of(tool, input), |_| scanning(input))? {
                Made::Answer(value) => Ok(value),
                Made::Routed(_) => Err("the work was of another call: try again".to_owned()),
            },
            "show_document" => {
                self.show(input)?;
                Ok(json!({"on_screen": self.open()?.circuit.name()}))
            }
            other => Err(format!("Circuito has no tool \"{other}\"")),
        }
    }

    fn review(&mut self) -> Option<String> {
        self.settle();
        review(self.ws.active()?)
    }

    fn describe(&self, tool: &str, input: &Value) -> Option<String> {
        let word = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
        Some(match tool {
            "library" => tr("Look through the parts and footprints").to_owned(),
            "read_circuit" => tr("Read what is open").to_owned(),
            "draw_circuit" if !word("title").is_empty() => {
                trf("Draw the circuit {}", &[word("title")])
            }
            "draw_circuit" => tr("Draw a circuit").to_owned(),
            "edit_circuit" => tr("Change the circuit").to_owned(),
            "open_deck" => tr("Open a SPICE deck").to_owned(),
            "simulation" => tr("Simulate the circuit and measure it").to_owned(),
            "check" => tr("Check the rules").to_owned(),
            "make_board" => tr("Make the board").to_owned(),
            "edit_board" => tr("Change the board").to_owned(),
            "route_board" => tr("Route the board").to_owned(),
            "run_plc" => tr("Simulate the controller program").to_owned(),
            "show_document" => tr("Show a document").to_owned(),
            "view" => tr("Look at the screen").to_owned(),
            _ => return None,
        })
    }

    fn suggestions(&self, _lang: Lang) -> Vec<String> {
        [
            tr("Design a 5 V supply from a 12 V input with a Zener and a transistor"),
            tr("Draw a 1 kHz low-pass filter with an op-amp and check its response"),
            tr("Make the board of this circuit with a ground pour and route it"),
            tr("Write the start and stop program of a motor and test it"),
        ]
        .map(str::to_owned)
        .to_vec()
    }

    fn undo_depth(&mut self) -> usize {
        self.state.dropped + self.state.history.len()
    }

    fn undo(&mut self, steps: usize) -> Result<(), String> {
        for _ in 0..steps {
            let Some(step) = self.state.history.pop() else {
                return Ok(());
            };
            if !self.take_back(&step) {
                self.state.history.push(step);
                return Err(tr(
                    "It was changed after the assistant worked on it, so it stays as it is.",
                )
                .to_owned());
            }
        }
        Ok(())
    }
}

/// What is wrong with the document on screen, for the model to look at before it says it is done.
fn review(doc: &Open) -> Option<String> {
    let mut found: Vec<String> = Vec::new();
    if doc.is_board() {
        let report = board::check(doc, 12);
        let count = |key: &str| report.get(key).and_then(Value::as_u64).unwrap_or(0);
        if count("errors") > 0 {
            found.push(format!(
                "the board has {} design rule errors: {}",
                count("errors"),
                report.get("findings").unwrap_or(&Value::Null)
            ));
        }
        if count("unrouted") > 0 {
            found.push(format!(
                "{} connections of the board are not routed",
                count("unrouted")
            ));
        }
    } else {
        if doc.counts().0 > 0 {
            found.push(format!(
                "the rules check found errors: {}",
                circuit::findings(doc, doc.counts().0.min(12))
            ));
        }
        if let Some(why) = &doc.circuit.blocked {
            found.push(format!("the circuit cannot be simulated: {why}"));
        }
        for (run, analysis) in doc.runs.iter().zip(doc.circuit.analyses()) {
            if let RunState::Failed(why) = run {
                found.push(format!("the analysis {analysis} failed: {why}"));
            }
        }
    }
    (!found.is_empty()).then(|| found.join("\n"))
}
