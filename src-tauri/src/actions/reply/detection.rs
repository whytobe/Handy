//! Resolve identities on device before assembling the prompt. Only explicit
//! rules on structural metadata can activate a profile without confirmation.
use super::{attribution, WindowContext, WindowContextSnapshot};
use crate::settings::{RememberedChat, ReplyProfile, SmartReplySettings};

#[derive(Clone)]
pub(super) struct Detection {
    pub source: &'static str,
    pub rule: String,
    pub profile: Option<usize>,
    pub suggestion: Option<usize>,
}

fn key(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn contains(text: &str, rule: &str) -> bool {
    let rule = key(rule);
    if rule.is_empty() {
        return false;
    }
    // Short Latin acronyms should not match inside unrelated words.
    let word = |c: char| c.is_ascii_alphanumeric();
    text.match_indices(&rule).any(|(i, _)| {
        !(rule.starts_with(word) && text[..i].ends_with(word)
            || rule.ends_with(word) && text[i + rule.len()..].starts_with(word))
    })
}

pub(super) fn chat(
    target: &WindowContextSnapshot,
    window: &WindowContext,
) -> Option<RememberedChat> {
    let bundle_id = target.app.as_ref()?.bundle_id.trim();
    let header = window.chat_header.as_deref()?.trim();
    if bundle_id.is_empty()
        || header.is_empty()
        || header.contains(char::is_control)
        || header.chars().count() > 160
        || window.skipped_for_privacy
        || target.skipped_for_privacy
    {
        return None;
    }
    Some(RememberedChat {
        bundle_id: bundle_id.into(),
        header: header.into(),
    })
}

pub(super) fn remembers(profile: &ReplyProfile, chat: &RememberedChat) -> bool {
    profile.remembered_chats.iter().any(|c| same_chat(c, chat))
}

pub(super) fn same_chat(a: &RememberedChat, b: &RememberedChat) -> bool {
    a.bundle_id.eq_ignore_ascii_case(&b.bundle_id) && key(&a.header) == key(&b.header)
}

impl Detection {
    pub fn empty(source: &'static str) -> Self {
        Self {
            source,
            rule: String::new(),
            profile: None,
            suggestion: None,
        }
    }

    fn unique<'a>(
        source: &'static str,
        mut matches: impl Iterator<Item = (usize, &'a String)>,
    ) -> Option<Self> {
        let (index, rule) = matches.next()?;
        if matches.next().is_some() {
            return Some(Self::empty("ambiguous"));
        }
        let weak = matches!(source, "participants" | "keywords");
        Some(Self {
            source,
            rule: rule.clone(),
            profile: (!weak).then_some(index),
            suggestion: weak.then_some(index),
        })
    }

    pub fn resolve(
        prefs: &SmartReplySettings,
        target: &WindowContextSnapshot,
        window: &WindowContext,
    ) -> Self {
        let profiles = &prefs.profiles;
        if window.skipped_for_privacy || target.skipped_for_privacy || profiles.is_empty() {
            return Self::empty("global");
        }
        if let Some(chat) = chat(target, window) {
            if let Some(hit) = Self::unique(
                "remembered",
                profiles
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| remembers(p, &chat).then_some((i, &chat.header))),
            ) {
                return hit;
            }
            let header = key(&chat.header);
            if let Some(hit) = Self::unique(
                "header",
                profiles.iter().enumerate().filter_map(|(i, p)| {
                    p.chat_names
                        .iter()
                        .find(|r| contains(&header, r))
                        .map(|r| (i, r))
                }),
            ) {
                return hit;
            }
        }
        let bundle = target.app.as_ref().map_or("", |a| a.bundle_id.as_str());
        match prefs.matching_profile(bundle, target.title.as_deref().unwrap_or_default()) {
            Err(_) => return Self::empty("ambiguous"),
            Ok(Some(i)) => {
                let p = &profiles[i];
                let (source, rule) = if p.window_title.trim().is_empty() {
                    ("app", &p.bundle_id)
                } else {
                    ("title", &p.window_title)
                };
                return Self {
                    source,
                    rule: rule.clone(),
                    profile: Some(i),
                    suggestion: None,
                };
            }
            Ok(None) => {}
        }
        if profiles.iter().any(|p| !p.participants.is_empty()) {
            let names = attribution::analyze(window, &[])
                .candidates
                .iter()
                .map(|s| key(s))
                .collect::<Vec<_>>();
            if let Some(hit) = Self::unique(
                "participants",
                profiles.iter().enumerate().filter_map(|(i, p)| {
                    p.participants
                        .iter()
                        .find(|r| names.iter().any(|name| contains(name, r)))
                        .map(|r| (i, r))
                }),
            ) {
                return hit;
            }
        }
        let text = key(attribution::recent_text(window).0);
        Self::unique(
            "keywords",
            profiles.iter().enumerate().filter_map(|(i, p)| {
                p.keywords
                    .iter()
                    .find(|r| contains(&text, r))
                    .map(|r| (i, r))
            }),
        )
        .unwrap_or_else(|| Self::empty("global"))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Direction, Session};
    use super::*;
    use crate::context::AppInfo;

    fn fixture() -> (SmartReplySettings, WindowContextSnapshot, WindowContext) {
        let prefs=serde_json::from_value(serde_json::json!({"profiles":[
            {"name":"Work","chat_names":["North","NWK"],"participants":["Dara"],"keywords":["conversion"],"identity":"PrivateWork"},
            {"name":"Travel","chat_names":["Cab Go"],"bundle_id":"app.slack","window_title":"CabGo","keywords":["booking"],"identity":"PrivateTravel"},
            {"name":"Home"}
        ]})).unwrap();
        let target = WindowContextSnapshot {
            app: Some(AppInfo {
                name: "Telegram".into(),
                bundle_id: "app.telegram".into(),
            }),
            ..Default::default()
        };
        let window = WindowContext {
            chat_header: Some("Team - North".into()),
            ax_text: Some("Cab Go\nbooking".into()),
            sidebar_filtered: true,
            ocr_text: Some("Dara Smith: Booking?".into()),
            ..Default::default()
        };
        (prefs, target, window)
    }

    #[test]
    fn active_header_beats_sidebar_title_and_topics() {
        let (prefs, mut target, mut w) = fixture();
        for app in ["app.telegram", "app.line", "app.slack"] {
            target.app.as_mut().unwrap().bundle_id = app.into();
            target.title = Some("CabGo".into());
            let d = Detection::resolve(&prefs, &target, &w);
            assert_eq!((d.source, d.profile), ("header", Some(0)));
        }
        w.chat_header = Some("northwest".into());
        assert_eq!(Detection::resolve(&prefs, &target, &w).source, "title");
        w.chat_header = Some("NWK & CAB  GO".into());
        let conflict = Detection::resolve(&prefs, &target, &w);
        assert_eq!(
            (conflict.source, conflict.profile, conflict.suggestion),
            ("ambiguous", None, None)
        );
    }

    #[test]
    fn weak_evidence_never_activates_private_context() {
        let (prefs, target, mut w) = fixture();
        w.chat_header = None;
        let mut settings = crate::settings::get_default_settings();
        settings.smart_reply = prefs.clone();
        let mut s = Session::new(&settings, target.clone(), w.clone(), Some("Say yes"));
        s.configure(&settings);
        assert_eq!(s.direction.detection.source, "participants");
        assert_eq!(s.direction.detection.suggestion, Some(0));
        assert_eq!(s.direction.profile, None);
        assert!(s.review());
        assert!(!s.prompt.contains("PrivateWork") && !s.prompt.contains("PrivateTravel"));
        w.ocr_text = Some("Mek: North booking".into());
        let d = Detection::resolve(&prefs, &target, &w);
        assert_eq!(
            (d.source, d.suggestion, d.profile),
            ("keywords", Some(1), None)
        );
        w.ocr_text = None;
        assert_eq!(Detection::resolve(&prefs, &target, &w).source, "global");
    }

    #[test]
    fn manual_choice_can_be_remembered_for_one_exact_chat_and_forgotten() {
        let (mut prefs, mut target, mut w) = fixture();
        let mut direction = Direction::new(&prefs, &target, &w, None);
        direction.change("profile", "2", &w).unwrap();
        assert_eq!(direction.detection.source, "manual");
        let entry = chat(&target, &w).unwrap();
        direction
            .set_remembered(&mut prefs, entry.clone(), true)
            .unwrap();
        w.chat_header = Some("team -   NORTH".into());
        let mut fresh = Direction::new(&prefs, &target, &w, None);
        assert_eq!(
            (fresh.detection.source, fresh.profile),
            ("remembered", Some(2))
        );
        target.app.as_mut().unwrap().bundle_id = "app.line".into();
        assert_eq!(Detection::resolve(&prefs, &target, &w).profile, Some(0));
        target.app.as_mut().unwrap().bundle_id = "app.telegram".into();
        w.chat_header = Some("Team - North 2".into());
        assert_eq!(Detection::resolve(&prefs, &target, &w).profile, Some(0));
        fresh
            .set_remembered(&mut prefs, entry.clone(), false)
            .unwrap();
        assert!(prefs.profiles[2].remembered_chats.is_empty());
        prefs.profiles.swap(0, 2);
        assert!(fresh.set_remembered(&mut prefs, entry, true).is_err());
    }
}
