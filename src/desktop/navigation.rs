use eframe::egui::{self, Key, Modifiers};
use snepit::model::Id;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    #[default]
    Snippets,
    History,
}

impl Pane {
    pub fn left(self) -> Self {
        match self {
            Self::History => Self::Snippets,
            _ => Self::Sidebar,
        }
    }

    pub fn right(self) -> Self {
        match self {
            Self::Sidebar => Self::Snippets,
            _ => Self::History,
        }
    }

    pub fn cycle(self, reverse: bool) -> Self {
        match (self, reverse) {
            (Self::Sidebar, true) => Self::History,
            (Self::History, false) => Self::Sidebar,
            (_, true) => self.left(),
            (_, false) => self.right(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Context(Option<usize>),
    Project(Option<Id>),
}

pub fn pressed(ctx: &egui::Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|i| i.modifiers.matches_exact(modifiers) && i.consume_key(modifiers, key))
}

pub fn navigate(ctx: &egui::Context, cursor: usize, last: usize, pending_g: &mut bool) -> usize {
    if pressed(ctx, Modifiers::NONE, Key::G) {
        *pending_g = !*pending_g;
        return if *pending_g { cursor } else { 0 };
    }
    if ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key { pressed: true, .. }
                    | egui::Event::PointerButton { pressed: true, .. }
            )
        })
    }) {
        *pending_g = false;
    }
    let key = |k| pressed(ctx, Modifiers::NONE, k);
    if pressed(ctx, Modifiers::SHIFT, Key::G) {
        last
    } else if key(Key::ArrowDown) || key(Key::J) {
        (cursor + 1).min(last)
    } else if key(Key::ArrowUp) || key(Key::K) {
        cursor.saturating_sub(1)
    } else {
        cursor
    }
}
