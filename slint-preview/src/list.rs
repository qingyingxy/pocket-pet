//! Filtering is local to the panel. Always return source indices so filtered
//! results can never toggle a different record or change the pet's browsing order.
use super::{reminders, Note, Section, Store};
use std::cmp::Reverse;

pub(super) fn matches(note: &Note, terms: &[&str]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let body = note.text.to_lowercase();
    terms.iter().all(|term| {
        body.contains(term)
            || note
                .files
                .iter()
                .any(|f| f.name.to_lowercase().contains(term))
            || note
                .images
                .iter()
                .filter_map(|path| super::attachments::image_name(path))
                .any(|name| name.to_lowercase().contains(term))
    })
}

pub(super) fn rows(
    store: &Store,
    section: Section,
    search: Option<&str>,
    now: u64,
    editing: i32,
) -> Vec<usize> {
    let query = search.unwrap_or_default().to_lowercase();
    let words = query.split_whitespace().collect::<Vec<_>>();
    let note = |i: usize| store.visible_note(i);
    let mut rows: Vec<_> = (0..store.data.notes.len())
        .rev()
        .filter(|&i| {
            let n = note(i);
            if search.is_some() {
                // Keep an active editor mounted when an edit changes its own match.
                return editing == i as i32 || matches(n, &words);
            }
            match section {
                Section::Pending => !n.done,
                Section::Reminders => !n.done && n.remind_at.is_some(),
                Section::Completed => n.done,
            }
        })
        .collect();
    if section == Section::Reminders && search.is_none() {
        rows.sort_unstable_by_key(|&i| (note(i).remind_at, Reverse(i)));
    } else {
        rows.sort_unstable_by_key(|&i| {
            let n = note(i);
            (
                n.done,
                !reminders::is_due(n.remind_at, n.done, now),
                Reverse(i),
            )
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Attachment;
    #[test]
    fn query_covers_chinese_text_and_display_names_without_exposing_paths() {
        let note = Note {
            text: "核对 API 文档".into(),
            images: vec!["batch/1-首页截图.PNG".into()],
            files: vec![Attachment {
                name: "设计稿.PDF".into(),
                path: "private/copy.pdf".into(),
            }],
            ..Note::default()
        };
        assert!(matches(&note, &["核对", "api", "设计", "pdf"]));
        assert!(matches(&note, &[]));
        assert!(matches(&note, &["首页", "png"]));
        assert!(!matches(&note, &["batch"]));
        assert!(!matches(&note, &["api", "private"]));
        assert!(!matches(&note, &["未找到"]));
    }
}
