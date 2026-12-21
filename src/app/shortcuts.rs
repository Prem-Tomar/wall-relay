//! A saved binding addresses a stable display ID or a named profile.
//! The native registration lives exactly as long as the binding is active.
use super::{App, view::model};
use crate::platform;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum Action {
    Identify,
    Profile(String),
    Playback { operation: String, target: String },
}

const KEYS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const MODS: [&str; 4] = [
    "Ctrl + Alt",
    "Ctrl + Shift",
    "Alt + Shift",
    "Ctrl + Alt + Shift",
];
pub(super) const BASE: i32 = 1000;

#[derive(Default)]
pub(super) struct Shortcuts {
    registered: BTreeMap<u16, platform::Hotkey>,
}

fn describe(id: u16) -> Option<String> {
    let i = id as usize;
    Some(format!(
        "{} + {}",
        MODS.get(i / KEYS.len())?,
        KEYS.as_bytes()[i % KEYS.len()] as char
    ))
}

fn bind(saved: &mut BTreeMap<u16, Action>, action: Action, id: u16) -> Result<(), String> {
    if describe(id).is_none() {
        return Err("Choose a key combination.".into());
    }
    if saved.get(&id).is_some_and(|a| a != &action) {
        return Err("Already assigned. Clear the other action first.".into());
    }
    saved.retain(|_, a| a != &action);
    saved.insert(id, action);
    Ok(())
}

impl App {
    pub(super) fn restore_shortcuts(&mut self) {
        let mut failed = vec![];
        for id in self.config.shortcuts.keys().copied().collect::<Vec<_>>() {
            if let Err(e) = self.register_shortcut(id) {
                failed.push(e)
            }
        }
        if !failed.is_empty() {
            self.notice = failed.join(" · ")
        }
    }

    fn register_shortcut(&mut self, id: u16) -> Result<(), String> {
        let title = describe(id).ok_or("Invalid saved shortcut.")?;
        if self.path.is_some() && !self.shortcuts.registered.contains_key(&id) {
            let i = id as usize;
            let token = platform::hotkey(
                BASE + i as i32,
                i / KEYS.len(),
                KEYS.as_bytes()[i % KEYS.len()],
            )
            .map_err(|e| {
                format!("{title} unavailable. Check reserved keys or permissions ({e}).")
            })?;
            self.shortcuts.registered.insert(id, token);
        }
        Ok(())
    }

    pub(super) fn sync_shortcuts(&mut self) {
        self.shortcuts
            .registered
            .retain(|id, _| self.config.shortcuts.contains_key(id));
    }

    fn shortcut_choices(&self) -> Vec<(String, Action)> {
        let mut choices = vec![("Identify displays".into(), Action::Identify)];
        for name in self.config.setups.keys() {
            choices.push((
                format!("Apply profile · {name}"),
                Action::Profile(name.clone()),
            ));
        }
        for (op, title) in [
            ("next", "Next"),
            ("previous", "Previous"),
            ("toggle", "Pause / resume"),
        ] {
            let mut targets = vec![("*".to_owned(), "All slideshows".to_owned())];
            targets.extend(
                self.screens
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.caps.mirror.is_none())
                    .map(|(i, s)| (s.key.clone(), format!("{} · {}", i + 1, s.name))),
            );
            for (target, label) in targets {
                choices.push((
                    format!("{title} · {label}"),
                    Action::Playback {
                        operation: op.into(),
                        target,
                    },
                ));
            }
        }
        for action in self.config.shortcuts.values() {
            if !choices.iter().any(|(_, candidate)| candidate == action) {
                choices.push((
                    match action {
                        Action::Playback { operation, .. } => {
                            format!("{operation} · Disconnected display")
                        }
                        _ => "Unavailable action".to_string(),
                    },
                    action.clone(),
                ))
            }
        }
        choices
    }

    pub(super) fn show_shortcuts(&self) {
        let Some(ui) = &self.ui else { return };
        let choices = self.shortcut_choices();
        let names = choices
            .iter()
            .map(
                |(name, action)| match self.config.shortcuts.iter().find(|(_, a)| *a == action) {
                    Some((&id, _)) => format!(
                        "{}   ·   {}{}",
                        name,
                        describe(id).unwrap_or_default(),
                        if self.path.is_some() && !self.shortcuts.registered.contains_key(&id) {
                            " (inactive)"
                        } else {
                            ""
                        }
                    )
                    .into(),
                    None => name.as_str().into(),
                },
            )
            .collect();
        ui.set_shortcut_actions(model(names));
        ui.set_shortcut_keys(model(KEYS.chars().map(|k| k.to_string().into()).collect()));
        ui.set_shortcut_mods(model(MODS.iter().map(|s| (*s).into()).collect()));
    }

    pub(super) fn edit_shortcut(&mut self, cmd: &str) -> Result<(), String> {
        let ui = self.ui.as_ref().ok_or("Open Settings first.")?;
        let mut next = self.config.shortcuts.clone();
        if cmd == "shortcut-reset" {
            next.clear();
        } else {
            let (_, action) = self
                .shortcut_choices()
                .get(ui.get_shortcut_action() as usize)
                .cloned()
                .ok_or("Select an action.")?;
            if cmd == "shortcut-clear" {
                next.retain(|_, a| a != &action)
            } else {
                let m = ui.get_shortcut_mod();
                let k = ui.get_shortcut_key();
                if !(0..MODS.len() as i32).contains(&m) || !(0..KEYS.len() as i32).contains(&k) {
                    return Err("Select a key and modifiers.".into());
                }
                let id = (m * KEYS.len() as i32 + k) as u16;
                bind(&mut next, action, id)?;
                // Register the replacement before dropping the old binding.
                self.register_shortcut(id)?;
            }
        }
        self.config.shortcuts = next;
        self.sync_shortcuts();
        self.show_shortcuts();
        Ok(())
    }

    pub(super) fn shortcut(&mut self, event: i32) -> Result<(), String> {
        let id = (event - BASE) as u16;
        if self.editor.pending.is_some()
            || (self.path.is_some() && !self.shortcuts.registered.contains_key(&id))
        {
            return Ok(());
        }
        match self.config.shortcuts.get(&id).cloned() {
            Some(Action::Identify) => self.identify(),
            Some(Action::Profile(name)) => {
                self.load_setup(&name)?;
                self.begin_preview(Some(name))
            }
            Some(Action::Playback { operation, target }) => {
                let keys: Vec<_> = self
                    .slideshows()
                    .0
                    .into_iter()
                    .filter(|k| target == "*" || k == &target)
                    .collect();
                if keys.is_empty() {
                    return Err("No matching slideshow is available.".into());
                }
                let paused = keys.iter().all(|k| self.config.displays[k].paused);
                for key in keys {
                    match operation.as_str() {
                        "next" | "previous" => self.step(&key, operation == "next"),
                        "toggle" => self.profile(&key).paused = !paused,
                        _ => return Err("Unknown shortcut action.".into()),
                    }
                }
                self.update();
                Ok(())
            }
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_binding_preserves_previous_action() {
        let mut saved = BTreeMap::new();
        bind(&mut saved, Action::Identify, 0).unwrap();
        assert!(bind(&mut saved, Action::Profile("Work".into()), 0).is_err());
        assert_eq!(saved[&0], Action::Identify);
        bind(&mut saved, Action::Identify, 37).unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(describe(37).unwrap(), "Ctrl + Shift + B");
        assert!(describe(144).is_none());
    }
}
