//! The first start, and what changed after an update.
use std::fs;

use eframe::egui::{Align, Context, Rect, Ui, pos2, vec2};

use super::{
    App, FolderTarget,
    dialogs::Dialog,
    kit::{self, Font, rect},
    trail,
};
use crate::sources::{self, SourceKind};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Up to three changes in this version: a name and a short explanation.
pub(super) fn news() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("../../packaging/whats-new.txt")
        .lines()
        .filter_map(|line| line.split_once(": "))
        .take(3)
}

#[derive(PartialEq)]
pub(super) enum Start {
    First,
    Updated,
    Usual,
}

/// How this start compares to the last one. Remembers the version.
pub(super) fn start() -> Start {
    let Ok(path) = crate::persistence::config_path("last-version") else {
        return Start::Usual;
    };
    let last = fs::read_to_string(&path).ok();
    if last.as_deref() == Some(VERSION) {
        return Start::Usual;
    }
    let saved = path
        .parent()
        .is_some_and(|folder| fs::create_dir_all(folder).is_ok())
        && fs::write(&path, VERSION).is_ok();
    match last {
        // Unsaved, it would come back on every start.
        _ if !saved => Start::Usual,
        None => Start::First,
        Some(_) => Start::Updated,
    }
}

impl App {
    /// Whether to explain how to begin: on the first start, until there are mods.
    pub(super) fn first_start(&self) -> bool {
        self.welcome
            && !self.scanning
            && self
                .sources
                .iter()
                .all(|source| source.kind == SourceKind::Workshop)
            && self.repositories.saved.is_empty()
            && self.config_error.is_none()
    }

    pub(super) fn welcome_dialog(&mut self, ctx: &Context) {
        let arma = self.game.clone();
        let found = arma.is_some();
        let mut skip = false;
        let import = self.arma3sync.is_some();
        let shift = if import { 64.0 } else { 0.0 };
        let closed = kit::modal(ctx, "welcome", vec2(840.0, 440.0 + shift), |ui, area| {
            let left = self.trail_side(ui, area, if found { 2 } else { 1 });
            let width = area.right() - 32.0 - left;
            side_title(
                ui,
                area,
                "Welcome to Stepoff",
                "Three steps and you are in the game.",
            );
            let row = |y: f32, height: f32| rect(left, area.top() + y, width, height);

            let first = row(108.0, 56.0);
            step(
                ui,
                first,
                1,
                if found { State::Done } else { State::Now },
                if found {
                    "Arma 3 found"
                } else {
                    "Arma 3 was not found"
                },
                arma.as_deref()
                    .unwrap_or("Install it in Steam, or pick its folder."),
            );
            if !found
                && kit::button("Pick the Arma 3 folder")
                    .primary()
                    .show(ui, kit::inset_right(first, 16.0, 176.0, 36.0))
                    .clicked()
            {
                self.pick_folder(FolderTarget::Game, "Select your Arma 3 folder");
            }

            if import {
                let place = row(172.0, 56.0);
                step(
                    ui,
                    place,
                    2,
                    State::Now,
                    "Coming from Arma3Sync?",
                    "Take over its repositories, servers, groups and profiles.",
                );
                if kit::button("Import")
                    .primary()
                    .show(ui, kit::inset_right(place, 16.0, 100.0, 36.0))
                    .clicked()
                {
                    self.open_import(None);
                }
            }

            let second = row(172.0 + shift, 112.0);
            step(
                ui,
                second,
                2,
                if import { State::Later } else { State::Now },
                if import {
                    "Or start fresh"
                } else {
                    "Get your mods"
                },
                "Your unit gives you its repository address. Mods you already have work too.",
            );
            let place = |x: f32, width: f32| rect(left + x, second.top() + 62.0, width, 36.0);
            let mut repository = kit::button("Add a repository");
            if found && !import {
                repository = repository.primary();
            }
            if repository.show(ui, place(56.0, 140.0)).clicked() {
                self.open_repository_form();
            }
            if kit::button("Use Steam Workshop mods")
                .enabled(found)
                .show(ui, place(204.0, 178.0))
                .clicked()
            {
                // Usually connected already; then there is nothing left to do.
                if self.sources.is_empty() {
                    let result = sources::add_workshop();
                    self.welcome = result.is_err();
                    self.change_sources(result);
                } else {
                    self.welcome = false;
                }
            }
            if kit::button("Pick a mod folder")
                .show(ui, place(390.0, 130.0))
                .clicked()
            {
                self.pick_folder(FolderTarget::Source, "Select an addon folder");
            }

            step(
                ui,
                row(292.0 + shift, 56.0),
                3,
                State::Later,
                "Choose a server and start",
                "At the bottom of the window. Without a server, Arma opens its main menu.",
            );
            skip = kit::button("Skip")
                .show(
                    ui,
                    rect(area.right() - 132.0, area.bottom() - 64.0, 100.0, 36.0),
                )
                .clicked();
        });
        if closed || skip {
            self.welcome = false;
        }
    }

    pub(super) fn news_dialog(&mut self, ctx: &Context) -> Option<Dialog> {
        let mut close = false;
        let closed = kit::modal(ctx, "news", vec2(640.0, trail::SIZE.y), |ui, area| {
            let left = self.trail_side(ui, area, trail::STEPS);
            let width = area.right() - 32.0 - left;
            side_title(
                ui,
                area,
                &format!("What's new in {VERSION}"),
                "The latest changes",
            );
            for (index, (name, text)) in news().enumerate() {
                let y = area.top() + 118.0 + index as f32 * 56.0;
                kit::dot(ui, pos2(left + 5.0, y + 11.0), 6.0, kit::colors().accent);
                kit::text(
                    ui,
                    rect(left + 20.0, y, width - 20.0, 20.0),
                    name,
                    Font::Semi.id(12.5),
                    kit::colors().text,
                    Align::Min,
                );
                kit::text(
                    ui,
                    rect(left + 20.0, y + 20.0, width - 20.0, 18.0),
                    text,
                    Font::Medium.id(11.5),
                    kit::colors().secondary,
                    Align::Min,
                );
            }
            close = kit::button("Got it")
                .primary()
                .show(
                    ui,
                    rect(area.right() - 180.0, area.bottom() - 64.0, 148.0, 36.0),
                )
                .clicked();
        });
        (!closed && !close).then_some(Dialog::News)
    }

    /// The trail on the left of a dialog, under its amber edge. Returns where
    /// the text beside it starts.
    pub(super) fn trail_side(&mut self, ui: &Ui, area: Rect, lit: usize) -> f32 {
        let side = Rect::from_min_max(
            pos2(area.left(), area.top() + 2.0),
            pos2(area.left() + trail::SIZE.x, area.bottom()),
        );
        self.trail
            .get_or_insert_with(|| trail::Trail::new(ui.ctx()))
            .show(ui, side, lit);
        side.right() + 32.0
    }
}

pub(super) fn side_title(ui: &Ui, area: Rect, title: &str, under: &str) {
    let left = area.left() + trail::SIZE.x + 32.0;
    let width = area.right() - 32.0 - left;
    kit::text(
        ui,
        rect(left, area.top() + 40.0, width, 30.0),
        title,
        Font::Bold.id(20.0),
        kit::colors().text,
        Align::Min,
    );
    kit::text(
        ui,
        rect(left, area.top() + 72.0, width, 18.0),
        under,
        Font::Medium.id(12.0),
        kit::colors().secondary,
        Align::Min,
    );
}

#[derive(PartialEq)]
enum State {
    Done,
    Now,
    Later,
}

fn step(ui: &Ui, area: Rect, number: usize, state: State, title: &str, text: &str) {
    let now = state == State::Now;
    kit::fill(
        ui,
        area,
        if now {
            kit::colors().input
        } else {
            kit::colors().surface
        },
    );
    if now {
        kit::fill(
            ui,
            rect(area.left(), area.top(), 2.0, area.height()),
            kit::colors().accent,
        );
    }
    let mark = rect(area.left() + 16.0, area.top() + 17.0, 22.0, 22.0);
    if state == State::Done {
        kit::icon(ui, mark.shrink(4.0), "check", kit::colors().text);
    } else {
        kit::text(
            ui,
            mark,
            &number.to_string(),
            Font::Bold.id(13.0),
            if now {
                kit::colors().accent
            } else {
                kit::colors().muted
            },
            Align::Center,
        );
    }
    let later = state == State::Later;
    let line = |y: f32, height: f32| {
        rect(
            area.left() + 56.0,
            area.top() + y,
            area.width() - 72.0,
            height,
        )
    };
    kit::text(
        ui,
        line(10.0, 20.0),
        title,
        Font::Semi.id(13.0),
        if later {
            kit::colors().secondary
        } else {
            kit::colors().text
        },
        Align::Min,
    );
    kit::text(
        ui,
        line(30.0, 18.0),
        text,
        Font::Medium.id(11.5),
        if later {
            kit::colors().muted
        } else {
            kit::colors().secondary
        },
        Align::Min,
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_line_of_news_has_a_name_and_a_text() {
        let lines = include_str!("../../packaging/whats-new.txt").lines();
        assert_eq!(super::news().count(), lines.count());
    }
}
