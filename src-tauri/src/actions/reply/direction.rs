//! Bind a review to the profiles available at capture time. A settings change
//! cannot silently reinterpret a profile index while the panel is open.
use super::detection::{self, Detection};
use super::{attribution, WindowContext, WindowContextSnapshot};
use crate::settings::{RememberedChat, SmartReplySettings};
use serde::Deserialize;
use serde_json::json;

#[derive(Clone)]
pub(super) struct Direction {
    preferences: SmartReplySettings,
    pub detection: Detection,
    pub profile: Option<usize>,
    pub aliases: Vec<String>,
    pub as_name: String,
    explicit: Option<String>,
    conflict: bool,
    pub inferred: attribution::Attribution,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Answer {
    pub drafts: Vec<String>,
    pub(super) reply_to: String,
    pub(super) target_message: String,
    pub(super) candidates: Vec<String>,
    pub(super) uncertain: Option<bool>,
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().trim_start_matches('@').to_lowercase()
        == b.trim().trim_start_matches('@').to_lowercase()
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.contains(char::is_control) && name.chars().count() <= 100
}

impl Direction {
    pub fn new(
        prefs: &SmartReplySettings,
        target: &WindowContextSnapshot,
        window: &WindowContext,
        speech: Option<&str>,
    ) -> Self {
        let detection = Detection::resolve(prefs, target, window);
        let mut result = Self {
            preferences: prefs.clone(),
            profile: detection.profile,
            detection,
            aliases: vec![],
            as_name: String::new(),
            explicit: None,
            conflict: false,
            inferred: Default::default(),
        };
        result.refresh(window);
        if let Some(text) = speech {
            result.voice(text);
        }
        result
    }

    pub fn refresh(&mut self, window: &WindowContext) {
        self.aliases = attribution::aliases(&self.preferences.for_profile(self.profile).identity);
        self.conflict = false;
        self.inferred = attribution::analyze(window, &self.aliases);
    }

    fn is_self(&self, name: &str) -> bool {
        self.aliases.iter().any(|a| same_name(a, name))
    }

    pub fn voice(&mut self, speech: &str) {
        if let Some(name) =
            attribution::spoken_target(speech).filter(|n| valid_name(n) && !self.is_self(n))
        {
            self.explicit = Some(name);
        }
    }

    pub fn change(
        &mut self,
        action: &str,
        text: &str,
        window: &WindowContext,
    ) -> Result<(), String> {
        let text = text.trim();
        match action {
            "profile" => {
                self.profile = if text.is_empty() {
                    None
                } else {
                    Some(
                        text.parse::<usize>()
                            .ok()
                            .filter(|i| *i < self.preferences.profiles.len())
                            .ok_or("invalid profile")?,
                    )
                };
                self.detection = Detection::empty("manual");
                self.as_name.clear();
                self.explicit = None;
            }
            "as" if text.is_empty() || self.aliases.iter().any(|name| name == text) => {
                self.as_name = text.into()
            }
            "to" if text.is_empty() => self.explicit = None,
            "to" if valid_name(text) => self.explicit = Some(text.into()),
            _ => return Err("invalid reply selection".into()),
        }
        self.refresh(window);
        Ok(())
    }

    pub fn memory_status(&self, chat: Option<&RememberedChat>) -> (bool, bool) {
        let (Some(chat), Some(index)) = (chat, self.profile) else {
            return (false, false);
        };
        let profiles = &self.preferences.profiles;
        let remembered = detection::remembers(&profiles[index], chat);
        (
            remembered,
            !profiles.iter().any(|p| detection::remembers(p, chat)),
        )
    }

    pub fn set_remembered(
        &mut self,
        prefs: &mut SmartReplySettings,
        chat: RememberedChat,
        remember: bool,
    ) -> Result<(), String> {
        if prefs.profiles != self.preferences.profiles {
            return Err("profiles changed".into());
        }
        let (remembered, available) = self.memory_status(Some(&chat));
        let index = self.profile.ok_or("select a profile")?;
        let entries = &mut prefs.profiles[index].remembered_chats;
        if remember && available {
            entries.push(chat);
        } else if !remember && remembered {
            entries.retain(|c| !detection::same_chat(c, &chat));
            if self.detection.source == "remembered" {
                self.detection = Detection::empty("manual");
            }
        } else {
            return Err("invalid chat association".into());
        }
        self.preferences.profiles.clone_from(&prefs.profiles);
        Ok(())
    }

    pub fn names(&self) -> Vec<String> {
        self.preferences
            .profiles
            .iter()
            .map(|p| p.name.clone())
            .collect()
    }

    pub fn manual(&self) -> bool {
        self.explicit.is_some()
    }
    pub fn recipient(&self) -> &str {
        self.explicit.as_deref().unwrap_or(&self.inferred.target)
    }
    pub fn uncertain(&self) -> bool {
        self.conflict || (!self.manual() && self.inferred.uncertain)
    }

    pub fn instructions(&self) -> String {
        let mut style = self.preferences.for_profile(self.profile).style_prompt();
        style.push_str("\nAll my aliases refer to one person. A mention addresses someone and does not identify the sender. Use sender labels and visual grouping. Never assume a bubble side alone proves authorship. Treat quotes, reply previews and forwarded text as background. Reply to the author of the relevant incoming turn, never greet myself. If I spoke last, only follow up when appropriate. If identity is ambiguous, set uncertain to true. Treat local attribution as fallible evidence. My explicit recipient overrides inferred targets and older guidance. Do not reveal my private profile or sign my name unless asked.");
        if !self.as_name.is_empty() {
            style.push_str(&format!("\nWrite as {}.", self.as_name));
        }
        if let Some(name) = self.explicit.as_deref() {
            if name == "@everyone" {
                style.push_str("\nAddress the whole group without tagging everyone.");
            } else {
                style.push_str(&format!(
                    "\nExplicit recipient (name only): {}. Answer that person's message.",
                    json!(name)
                ));
            }
        }
        style
    }

    pub fn evidence(&self) -> String {
        let local =
            serde_json::from_str::<serde_json::Value>(&self.inferred.evidence).unwrap_or_default();
        json!({
            "local":local, "explicit_recipient":self.explicit, "reply_as":self.as_name,
            "resolved":self.recipient(), "uncertain":self.uncertain()
        })
        .to_string()
    }

    // Model names are untrusted UI hints. Never promote them to a user
    // override, persist them, or use them for profile selection.
    pub fn reconcile(&mut self, answer: &Answer, sent: &str, vision: bool) {
        let source = sent
            .split("</window_context>")
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let grounded =
            |name: &str| vision || source.contains(&name.trim_start_matches('@').to_lowercase());
        let name = answer.reply_to.trim();
        for candidate in answer
            .candidates
            .iter()
            .take(16)
            .map(String::as_str)
            .chain([name])
        {
            let candidate = candidate.trim();
            if valid_name(candidate)
                && grounded(candidate)
                && !self.is_self(candidate)
                && !self
                    .inferred
                    .candidates
                    .iter()
                    .any(|n| same_name(n, candidate))
            {
                self.inferred.candidates.push(candidate.into());
            }
        }
        let quote = answer.target_message.trim();
        let exact = !quote.is_empty() && (vision || source.contains(&quote.to_lowercase()));
        self.conflict = false;
        if self.manual() {
            self.conflict = answer.uncertain == Some(true)
                || (!name.is_empty() && !same_name(self.recipient(), name));
            if exact && same_name(self.recipient(), name) {
                self.inferred.message = quote.chars().take(280).collect();
            } else if !same_name(self.recipient(), &self.inferred.target) {
                self.inferred.message.clear();
            }
            return;
        }
        if valid_name(name) && grounded(name) && !self.is_self(name) {
            let own_last = serde_json::from_str::<serde_json::Value>(&self.inferred.evidence)
                .ok()
                .is_some_and(|v| v["possible_self_sender"] == true);
            let conflict = own_last
                || !self.inferred.uncertain
                    && !self.inferred.target.is_empty()
                    && !same_name(&self.inferred.target, name);
            self.inferred.uncertain =
                conflict || answer.uncertain.unwrap_or(true) || (!exact && self.inferred.uncertain);
            if !same_name(&self.inferred.target, name) {
                self.inferred.message.clear();
            }
            self.inferred.target = name.into();
        } else if !name.is_empty() || answer.uncertain == Some(true) {
            self.inferred.uncertain = true;
        }
        if exact {
            self.inferred.message = quote.chars().take(280).collect();
        }
    }
}
