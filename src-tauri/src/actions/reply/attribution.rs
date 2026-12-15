//! Bounded hints from visible text. A mention identifies an addressee, not
//! the author. Keep ambiguous attribution available for correction in review.
use crate::context::WindowContext;
use once_cell::sync::Lazy;
use regex::Regex;

#[derive(Clone, Default)]
pub(super) struct Attribution {
    pub(super) candidates: Vec<String>,
    pub(super) target: String,
    pub(super) message: String,
    pub(super) uncertain: bool,
    pub(super) evidence: String,
}

fn key(value: &str) -> String {
    value.trim().trim_start_matches('@').to_lowercase()
}

pub(super) fn aliases(raw: &str) -> Vec<String> {
    let mut names = Vec::<String>::new();
    for name in raw.split([',', ';', '\n', '，', '、']).map(str::trim) {
        if !key(name).is_empty()
            && !names
                .iter()
                .any(|n| n.to_lowercase() == name.to_lowercase())
        {
            names.push(name.to_owned());
        }
    }
    names
}

// Restrict overrides to the start of a spoken command. Never scan the
// conversation itself for instructions, or infer a person from "reply briefly".
static COMMAND: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:(?:please|ช่วย|ฝาก|ลอง)\s*)*(?:(?:reply\s+to|respond\s+to|tell|answer|ask)\s+|(?:ตอบ(?:กลับ)?(?:ไป)?(?:หา|ให้)?|บอก|ถาม)\s*)(.+)$").expect("command syntax")
});
static NAME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^@?[\p{L}_][\p{L}\p{M}\p{N}._’'\-]*(?: [\p{L}][\p{L}\p{M}\p{N}._’'\-]*){0,2}$")
        .expect("name syntax")
});

pub(super) fn spoken_target(text: &str) -> Option<String> {
    let tail = COMMAND.captures(text.trim())?.get(1)?.as_str().trim();
    let first = tail
        .split_whitespace()
        .next()?
        .trim_matches([',', '.', ':', '!', '?']);
    if matches!(
        first.to_lowercase().as_str(),
        "everyone" | "everybody" | "all"
    ) || tail.starts_with("ทุกคน")
        || tail.starts_with("ทั้งกลุ่ม")
    {
        return Some("@everyone".into());
    }
    let name = ["ว่า", "แทน", "ด้วย", "หน่อย"]
        .iter()
        .fold(first, |name, suffix| {
            name.split_once(suffix).map_or(name, |(head, _)| head)
        });
    const PRONOUNS: &str = "him her them me it this that the my in briefly politely yes no you us a an our someone back";
    if !NAME.is_match(name)
        || name.chars().count() > 48
        || PRONOUNS
            .split_whitespace()
            .any(|word| word.eq_ignore_ascii_case(name))
    {
        return None;
    }
    // Thai instructions often attach an adverb directly to the verb. Require
    // whitespace or an honorific for Thai names unless an explicit ว่า follows.
    if name.starts_with(|c: char| ('ก'..='๛').contains(&c)) {
        const MODIFIERS: &str = concat!(
            "เขา ฉัน ผม เรา สั้น แบบ เป็น ไป แค่ เฉพาะ ภาษา ข้อความ กลับ คำถาม ",
            "ให้ เลย ดู หน่อย ยัง ตาม ไม่ คน มัน เขียน ทาง โอเค รับทราบ"
        );
        if MODIFIERS
            .split_whitespace()
            .any(|word| name.starts_with(word))
        {
            return None;
        }
        if !["คุณ", "พี่", "น้อง"].iter().any(|word| name.starts_with(word))
            && !tail.contains("ว่า")
            && !text.contains(&format!(" {name}"))
        {
            return None;
        }
    }
    Some(name.to_owned())
}

static QUOTE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?i)^(?:[>│┃↪“"]|(?:replying to|in reply to|forwarded(?: message)?|quoted|ตอบกลับข้อความ|ส่งต่อจาก|อ้างถึง)(?:\s|:|$))"#).expect("quote syntax")
});
static TIME: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:\[?\d{1,2}:\d{2}(?:\s?[ap]m)?\]?\s*)|(?:\s+\d{1,2}:\d{2}(?:\s?[ap]m)?$)")
        .expect("timestamp syntax")
});

fn self_label(name: &str, aliases: &[String]) -> bool {
    let normalized = key(name);
    matches!(normalized.as_str(), "you" | "me" | "คุณ" | "ฉัน")
        || aliases.iter().any(|a| key(a) == normalized)
}

fn mentions_me(body: &str, aliases: &[String]) -> bool {
    // A bare name in the middle of a sentence may be a third party reference.
    let lower = body.to_lowercase();
    aliases.iter().any(|alias| {
        let name = key(alias);
        if name.is_empty() {
            return false;
        }
        let handle = format!("@{name}");
        let boundary = |s: &str| {
            s.chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() && c != '_')
        };
        lower.match_indices(&handle).any(|(i, _)| {
            lower[..i]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric())
                && boundary(&lower[i + handle.len()..])
        }) || ["", "hi ", "hey ", "hello ", "คุณ", "พี่", "น้อง"]
            .iter()
            .any(|prefix| {
                lower
                    .strip_prefix(prefix)
                    .and_then(|s| s.strip_prefix(&name))
                    .is_some_and(boundary)
            })
    })
}

fn labeled(line: &str) -> Option<(&str, &str)> {
    let (speaker, body) = line.split_once([':', '：'])?;
    let speaker = speaker.trim();
    let body = body.trim();
    const LABELS: &str = "from to subject date sent reply forwarded search https http www note";
    (speaker.chars().count() <= 48
        && NAME.is_match(speaker)
        && !body.is_empty()
        && !body.starts_with("//")
        && !LABELS
            .split_whitespace()
            .any(|label| label.eq_ignore_ascii_case(speaker)))
    .then_some((speaker, body))
}

pub(super) fn recent_text(window: &WindowContext) -> (&str, Option<&str>, bool) {
    let selected = window
        .selected_text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let ocr = window
        .ocr_text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let source = ocr
        .or_else(|| {
            window
                .ax_text
                .as_deref()
                .filter(|_| !window.sidebar_filtered)
        })
        .unwrap_or_default();
    // Match the capture budgets so a discarded prefix cannot re-enter via hints.
    let source = selected.unwrap_or(source);
    let limit = if selected.is_some() { 2000 } else { 4000 };
    let text = source
        .char_indices()
        .rev()
        .nth(limit - 1)
        .map_or(source, |(start, _)| &source[start..]);
    (text, selected, ocr.is_some())
}

pub(super) fn analyze(window: &WindowContext, aliases: &[String]) -> Attribution {
    let mut out = Attribution {
        uncertain: true,
        ..Default::default()
    };
    if window.skipped_for_privacy {
        return out;
    }
    let (text, selected, used_ocr) = recent_text(window);
    let mut quote = false;
    let mut mine = false;
    let mut mention = false;
    let mut implicit = false;
    let mut previous = "";
    let mut forwarded_header = false;
    for raw in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let line = TIME.replace_all(raw, "");
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if forwarded_header {
            // A forward preview often puts the quoted author on its own row.
            forwarded_header = false;
            continue;
        }
        if QUOTE.is_match(line) {
            forwarded_header =
                line.to_lowercase().starts_with("forwarded") || line.starts_with("ส่งต่อจาก");
            quote = true;
            previous = "";
            continue;
        }
        let (sender, body, weak) = if let Some((sender, body)) = labeled(line) {
            (sender, body, false)
        } else if let Some((sender, body)) = line.split_once(" @").filter(|(sender, body)| {
            NAME.is_match(sender)
                && sender.chars().count() <= 48
                && mentions_me(&format!("@{body}"), aliases)
        }) {
            // A single OCR observation can contain the sender and mention.
            (sender, &line[line.len() - body.len() - 1..], true)
        } else if mentions_me(line, aliases)
            && NAME.is_match(previous)
            && previous.chars().count() <= 48
        {
            // OCR sometimes emits sender and body on separate lines.
            (previous, line, true)
        } else {
            // A later, unlabeled turn may have changed the active speaker.
            if !out.message.is_empty() {
                implicit = true;
            }
            previous = raw;
            continue;
        };
        previous = "";
        if QUOTE.is_match(body) {
            quote = true;
            continue;
        }
        let is_me = self_label(sender, aliases);
        if !is_me && !out.candidates.iter().any(|s| key(s) == key(sender)) {
            out.candidates.push(sender.to_owned());
        }
        mine = is_me;
        implicit = weak;
        mention = mentions_me(body, aliases);
        out.message = body.chars().take(180).collect();
        out.target = if mine {
            String::new()
        } else {
            sender.to_owned()
        };
    }
    if out.message.is_empty() {
        if let Some(s) = selected {
            out.message = s.chars().take(180).collect();
        }
        mention = text
            .lines()
            .rev()
            .filter(|s| !QUOTE.is_match(s.trim()))
            .take(3)
            .any(|s| mentions_me(s.trim(), aliases));
    }
    out.candidates.reverse();
    out.candidates.truncate(12);
    out.uncertain = out.target.is_empty()
        || implicit
        || (out.candidates.len() > 1 && !mention && selected.is_none());
    let source = if selected.is_some() {
        "selection"
    } else if used_ocr {
        "ocr"
    } else {
        "accessibility"
    };
    out.evidence = serde_json::json!({
        "source": source,
        "sender_hint": out.target,
        "possible_self_sender": mine,
        "mentions_me": mention,
        "quote_or_forward_seen": quote,
        "uncertain": out.uncertain
    })
    .to_string();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(text: &str) -> WindowContext {
        WindowContext {
            ocr_text: Some(text.into()),
            ..Default::default()
        }
    }

    #[test]
    fn author_is_not_the_mention_or_quoted_participant() {
        let names = aliases("Kai, @KaiX;ไก่\nKai");
        assert_eq!(names, ["Kai", "@KaiX", "ไก่"]);
        let reply = analyze(
            &chat("Dara: Thanks\n[12:15] Mek: @kaix are you in?\n> Dara: I can attend."),
            &names,
        );
        assert_eq!(reply.target, "Mek");
        assert_eq!(reply.candidates, ["Mek", "Dara"]);
        assert!(!reply.uncertain);
        assert!(reply.evidence.contains(r#""quote_or_forward_seen":true"#));
        assert!(!reply.evidence.contains("I can attend"));
        assert!(mentions_me("พี่ไก่ ครับ", &names));
        assert!(!mentions_me("@kaix2 or foo@kaix.com", &names));
    }

    #[test]
    fn self_or_unlabeled_last_turn_needs_review() {
        let names = aliases("Kai, @KaiX");
        let own = analyze(&chat("Dara: Hello\nKaI: Hi"), &names);
        assert!(own.target.is_empty() && own.uncertain);
        assert_eq!(own.candidates, ["Dara"]);
        let implicit = analyze(&chat("Dara\n@kaix could you check?"), &names);
        assert_eq!(implicit.target, "Dara");
        assert!(implicit.uncertain);
        let inline = analyze(&chat("Dara @kaix can you check?"), &names);
        assert_eq!(inline.target, "Dara");
        assert_eq!(inline.message, "@kaix can you check?");
        let forwarded = analyze(&chat("Forwarded from Dara\nMek: copied"), &names);
        assert!(forwarded.target.is_empty());
        let group = analyze(&chat("Mek: OK\nDara: Anyone?"), &names);
        assert!(group.uncertain);
    }

    #[test]
    fn selection_and_privacy_override_automatic_hints() {
        let mut window = chat("Dara: Never send this prefix.");
        window.selected_text = Some("Mek: Can you check?".into());
        let selected = analyze(&window, &[]);
        assert_eq!(selected.target, "Mek");
        assert_eq!(selected.message, "Can you check?");
        assert!(!selected.evidence.contains("Dara"));
        window.skipped_for_privacy = true;
        assert!(analyze(&window, &[]).evidence.is_empty());
    }

    #[test]
    fn voice_commands_accept_explicit_recipients_not_style_instructions() {
        for (text, target) in [
            ("ตอบ Saxon แทน Matteo", "Saxon"),
            ("ตอบทุกคนในกลุ่ม", "@everyone"),
            ("ช่วยบอกพี่เมย์ว่ากำลังตรวจสอบ", "พี่เมย์"),
            ("Please reply to @Nida, thanks", "@Nida"),
            ("Tell everyone we are on time", "@everyone"),
        ] {
            assert_eq!(spoken_target(text).as_deref(), Some(target));
        }
        for text in [
            "ตอบสั้น ๆ",
            "ตอบเป็นภาษาอังกฤษ",
            "บอกเขาว่าโอเค",
            "reply briefly",
            "tell them later",
            "make this shorter",
        ] {
            assert_eq!(spoken_target(text), None);
        }
    }
}
