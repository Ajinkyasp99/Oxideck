//! What Claude Code and Codex are doing on this laptop.

use super::{Window, ago, dim, nothing, now, section, state};
use crate::local::{Request, ask};
use crate::tasks::{Agent, Approval, Task, TaskState};
use gtk4::prelude::*;
use gtk4::{Align, Box as Column, Button, Label, Orientation};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Weak;

pub struct Page {
    pub root: Column,
    cards: Column,
    waiting: Label,
    window: Weak<Window>,
    /// What the cards show now, with their times.
    shown: RefCell<Option<Vec<(Task, String)>>>,
}

impl Page {
    pub fn new(window: &Weak<Window>) -> Self {
        let cards = Column::new(Orientation::Vertical, 10);
        let waiting = state("", "waiting");
        waiting.set_visible(false);
        Self {
            root: section("Agents", &[waiting.upcast_ref()], &cards),
            cards,
            waiting,
            window: window.clone(),
            shown: RefCell::default(),
        }
    }

    pub fn show(&self, tasks: Vec<Task>) {
        let now = now();
        let tasks: Vec<_> = waiting_first(tasks)
            .into_iter()
            .map(|task| {
                let time = ago(task.updated, now);
                (task, time)
            })
            .collect();
        if self.shown.borrow().as_ref() == Some(&tasks) {
            return;
        }
        while let Some(card) = self.cards.first_child() {
            self.cards.remove(&card);
        }
        for (task, time) in &tasks {
            self.cards.append(&self.card(task, time));
        }
        if tasks.is_empty() {
            self.cards.append(&nothing(
                "utilities-terminal-symbolic",
                "Claude Code and Codex tasks on this laptop show up here.",
            ));
        }
        let waiting = tasks
            .iter()
            .filter(|(task, _)| task.state == TaskState::Waiting)
            .count();
        let verb = if waiting == 1 { "needs" } else { "need" };
        self.waiting.set_label(&format!("{waiting} {verb} you"));
        self.waiting.set_visible(waiting > 0);
        self.shown.replace(Some(tasks));
    }

    fn card(&self, task: &Task, time: &str) -> Column {
        let card = Column::builder()
            .orientation(Orientation::Vertical)
            .spacing(4)
            .css_classes(["oxideck-card"])
            .build();
        let folder = Path::new(&task.folder).file_name().unwrap_or_default();
        let folder = folder.to_string_lossy();
        let first = Column::new(Orientation::Horizontal, 12);
        let title = Label::builder()
            // Unknown if the task is older than the hub.
            .label(if task.title.is_empty() {
                &folder
            } else {
                task.title.as_str()
            })
            .halign(Align::Start)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        first.append(&title);
        let (text, class) = match task.state {
            TaskState::Running => ("Running", "running"),
            TaskState::Waiting => ("Needs you", "waiting"),
            TaskState::Done => ("Done", "done"),
            TaskState::Failed => ("Failed", "failed"),
            TaskState::Stopped => ("Stopped", "stopped"),
        };
        first.append(&state(text, class));
        if task.state == TaskState::Waiting {
            card.add_css_class("waiting");
        }
        card.append(&first);
        let agent = match task.agent {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        };
        card.append(&dim(&format!("{agent} in {folder}, {time}")));
        if !task.detail.is_empty() && task.approvals.is_empty() {
            let detail = Label::builder()
                .label(&task.detail)
                .halign(Align::Start)
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk4::pango::WrapMode::WordChar)
                .lines(3)
                .ellipsize(gtk4::pango::EllipsizeMode::End)
                .margin_top(6)
                .build();
            card.append(&detail);
        }
        for approval in &task.approvals {
            card.append(&self.approval(approval));
        }
        card
    }

    /// Shows everything that would be allowed, however long it is.
    fn approval(&self, approval: &Approval) -> Column {
        let request = Label::builder()
            .label(&approval.request)
            .xalign(0.0)
            .selectable(true)
            .wrap(true)
            .wrap_mode(gtk4::pango::WrapMode::WordChar)
            .css_classes(["oxideck-request"])
            .build();
        let buttons = Column::new(Orientation::Horizontal, 8);
        for (label, class, allow) in [("Allow", "suggested-action", true), ("Deny", "deny", false)]
        {
            let button = Button::builder().label(label).css_classes([class]).build();
            let (window, approval) = (self.window.clone(), approval.id.clone());
            button.connect_clicked(move |_| {
                if let Some(window) = window.upgrade() {
                    let approval = approval.clone();
                    window.say_if_failed(ask(&Request::Decide { approval, allow }));
                    window.refresh();
                }
            });
            buttons.append(&button);
        }
        let column = Column::builder()
            .orientation(Orientation::Vertical)
            .spacing(8)
            .margin_top(8)
            .build();
        column.append(
            &Label::builder()
                .label(format!("Wants to use {}", approval.tool))
                .halign(Align::Start)
                .build(),
        );
        column.append(&request);
        column.append(&buttons);
        column
    }
}

/// Otherwise in the order they came in.
fn waiting_first(mut tasks: Vec<Task>) -> Vec<Task> {
    tasks.sort_by_key(|task| task.state != TaskState::Waiting);
    tasks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_that_wait_for_the_user_come_first() {
        let task = |id: &str, state| Task {
            id: id.into(),
            agent: Agent::Claude,
            folder: "/work/shop".into(),
            title: String::new(),
            state,
            detail: String::new(),
            updated: 0,
            approvals: Vec::new(),
            pane: None,
            session: None,
        };
        let tasks = waiting_first(vec![
            task("1", TaskState::Running),
            task("2", TaskState::Waiting),
            task("3", TaskState::Done),
            task("4", TaskState::Waiting),
        ]);
        let order: Vec<_> = tasks.iter().map(|task| task.id.as_str()).collect();
        assert_eq!(order, ["2", "4", "1", "3"]);
    }
}
