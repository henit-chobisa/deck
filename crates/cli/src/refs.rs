//! Naming a ref on a command line.
//!
//! A ref is a file, a range and a note, and all three have to survive being one
//! shell argument. The shape is:
//!
//! ```text
//! src/batch.ts:140-148 decremented *twice* when the write fails
//! ```
//!
//! File, colon, range, then — after a single space — whatever is left is the
//! note. The note starts after the first colon that has a range after it, not
//! at the first space, because a path may have spaces in it, a Windows path has
//! a colon in it, and a note may have anything in it at all.
//!
//! A note may open with a name in brackets, which is what the prose calls the
//! pane:
//!
//! ```text
//! src/batch.ts:140-148 [retry] decremented *twice* when the write fails
//! ```

use std::path::PathBuf;

use deck_core::LineRange;
use deck_core::diagram::Diagram;

/// What a `--ref` argument said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// The file, as written.
    pub file: PathBuf,
    /// The lines to light up.
    pub range: LineRange,
    /// The note, if one was given.
    pub note: Option<String>,
    /// The pane's name, from a `[name]` at the front of the note.
    pub name: Option<String>,
    /// What the range should become, when the ref is a proposed change rather
    /// than something to look at. Set by the caller, not by the syntax.
    pub after: Option<String>,
    /// What the range replaced, when the change has already been made.
    pub before: Option<String>,
    /// What lines in the range held when the code ran. Set by the caller.
    pub values: Vec<deck_core::protocol::Value>,
}

/// What a `--diagram` argument said.
#[derive(Debug, Clone)]
pub struct Picture {
    /// What to draw, read from the file the argument named.
    pub diagram: Diagram,
    /// The note, if one was given.
    pub note: Option<String>,
    /// The pane's name, from a `[name]` at the front of the note.
    pub name: Option<String>,
}

/// Read one `--diagram` argument: a path, then the same `[name] note` a ref takes.
///
/// ```text
/// flows/import.json [flow] how a re-import reaches an existing collection
/// ```
///
/// The path is everything up to the first space, because a diagram is a file
/// this command wrote and a file this command wrote does not have a space in
/// its name — where a ref has to parse from the right to survive `C:\src`, this
/// only has to survive a note.
///
/// # Errors
///
/// When the file cannot be read, is not a diagram, or the name is not a name.
pub fn picture(argument: &str) -> anyhow::Result<Picture> {
    let (path, note) = match argument.split_once(' ') {
        Some((path, note)) => (path, Some(note.trim().to_string())),
        None => (argument, None),
    };
    anyhow::ensure!(!path.is_empty(), "no file in `{argument}`");

    let text = std::fs::read_to_string(path)
        .map_err(|err| anyhow::anyhow!("cannot read {path}: {err}"))?;
    let diagram = serde_json::from_str(&text)
        .map_err(|err| anyhow::anyhow!("{path} is not a diagram: {err}"))?;

    let (name, note) = named(note)?;
    Ok(Picture {
        diagram,
        name,
        note: note.filter(|note| !note.is_empty()),
    })
}

/// What a `--page` argument said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The markup, read from the file the argument named.
    pub html: String,
    /// The note, if one was given.
    pub note: Option<String>,
    /// The pane's name, from a `[name]` at the front of the note.
    pub name: Option<String>,
}

/// Read one `--page` argument: a path, then the same `[name] note` a ref takes.
///
/// ```text
/// merge.html [rows] two rows meeting, and which field survives
/// ```
///
/// # Errors
///
/// When the file cannot be read, or the name is not a name.
pub fn written(argument: &str) -> anyhow::Result<Written> {
    let (path, note) = match argument.split_once(' ') {
        Some((path, note)) => (path, Some(note.trim().to_string())),
        None => (argument, None),
    };
    anyhow::ensure!(!path.is_empty(), "no file in `{argument}`");

    let html = std::fs::read_to_string(path)
        .map_err(|err| anyhow::anyhow!("cannot read {path}: {err}"))?;
    let (name, note) = named(note)?;
    Ok(Written {
        html,
        name,
        note: note.filter(|note| !note.is_empty()),
    })
}

/// Read one `--ref` argument.
///
/// # Errors
///
/// When there is no `file:range` at the front of it, or the range is not two
/// numbers.
pub fn parse(argument: &str) -> anyhow::Result<Named> {
    let (target, note) = split_off_note(argument);
    let note = note.map(|note| note.trim().to_string());

    // From the right: `C:\src\batch.ts:140-148` has three colons in it and only
    // the last one separates the file from the lines.
    let (file, span) = target
        .rsplit_once(':')
        .ok_or_else(|| anyhow::anyhow!("expected file:first-last, got `{target}`"))?;
    anyhow::ensure!(!file.is_empty(), "no file in `{argument}`");

    let (first, last) = match span.split_once('-') {
        Some((first, last)) => (first, last),
        // A single line is a range of one, and writing `140` for it is what
        // anybody does when they mean one line.
        None => (span, span),
    };
    let number = |text: &str, which: &str| -> anyhow::Result<u32> {
        line_number(text).ok_or_else(|| {
            anyhow::anyhow!("`{text}` is not a {which} line number, in `{argument}`")
        })
    };

    let (name, note) = named(note)?;

    Ok(Named {
        file: PathBuf::from(file),
        range: LineRange::new(number(first, "first")?, number(last, "last")?),
        name,
        note: note.filter(|note| !note.is_empty()),
        // The syntax carries no replacement — `--after` and `--before` are
        // flags of their own, because a replacement is several lines and a ref
        // is one.
        after: None,
        before: None,
        values: Vec::new(),
    })
}

/// Where the `file:range` ends and the note begins.
///
/// Not at the first space: `docs/Design Notes.md:4-9` is one file. The end is
/// the first colon that has a range after it and then a space or nothing, so a
/// path keeps its spaces, a drive letter's colon is passed over, and a note
/// keeps any `b.rs:12` it mentions. An argument with no such colon splits at
/// the first space, and [`parse`] says what is wrong with what is left.
fn split_off_note(argument: &str) -> (&str, Option<&str>) {
    let is_range = |span: &str| match span.split_once('-') {
        Some((first, last)) => line_number(first).is_some() && line_number(last).is_some(),
        None => line_number(span).is_some(),
    };
    let boundary = argument.match_indices(':').find_map(|(colon, _)| {
        let rest = &argument[colon + 1..];
        let end = rest.find(' ').unwrap_or(rest.len());
        is_range(&rest[..end]).then_some(colon + 1 + end)
    });
    match boundary {
        Some(end) if end < argument.len() => (&argument[..end], Some(&argument[end + 1..])),
        Some(_) => (argument, None),
        None => match argument.split_once(' ') {
            Some((target, note)) => (target, Some(note)),
            None => (argument, None),
        },
    }
}

/// One end of a range, as [`parse`] reads it.
///
/// Finding where the range ends and reading it have to agree on what a number
/// is. When the finder knew only bare digits, `a.rs:+3 see b.rs:12` was split
/// at `b.rs:12` — a range the reader would have taken at `+3` — and the ref
/// pointed into a file named `a.rs:+3 see b.rs`.
fn line_number(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

/// A `[name]` at the front of a note, and the note after it.
///
/// Something that looks like a name and is not one is refused rather than left
/// in the note. An agent that wrote `[Retry]` meant to name the pane, and a note
/// that silently kept the brackets would leave every `[Retry]` in its prose
/// pointing at nothing.
fn named(note: Option<String>) -> anyhow::Result<(Option<String>, Option<String>)> {
    let Some(note) = note else {
        return Ok((None, None));
    };
    let Some((inside, rest)) = note
        .strip_prefix('[')
        .and_then(|after| after.split_once(']'))
    else {
        return Ok((None, Some(note)));
    };
    let wordlike = !inside.is_empty()
        && inside
            .chars()
            .all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_');
    if !wordlike {
        return Ok((None, Some(note)));
    }
    anyhow::ensure!(
        deck_core::protocol::valid_name(inside),
        "`[{inside}]` cannot name a pane. A name is one lowercase word, with \
         digits or dashes after the first letter, like `[retry]` or \
         `[batch-2]`; `pause` and `point` are taken."
    );
    Ok((Some(inside.to_string()), Some(rest.trim().to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_in_brackets_names_the_pane() {
        let got = named("src/batch.ts:140-148 [retry] decremented *twice*");
        assert_eq!(got.name.as_deref(), Some("retry"));
        assert_eq!(got.note.as_deref(), Some("decremented *twice*"));

        let bare = named("src/batch.ts:140-148 [batch-2]");
        assert_eq!(bare.name.as_deref(), Some("batch-2"));
        assert_eq!(bare.note, None);
    }

    #[test]
    fn a_name_that_cannot_be_one_is_refused_not_kept() {
        // `[Retry]` meant a name. Kept in the note, every `[Retry]` in the
        // prose would point at nothing, and nobody would be told why.
        assert!(parse("a.rs:1-2 [Retry] note").is_err());
        assert!(parse("a.rs:1-2 [pause] note").is_err());
        // Brackets around more than a word are just a note.
        let prose = named("a.rs:1-2 [see the other pane] note");
        assert_eq!(prose.name, None);
        assert_eq!(prose.note.as_deref(), Some("[see the other pane] note"));
    }

    #[test]
    fn a_ref_carries_no_replacement_of_its_own() {
        // `--after` is a flag rather than part of the syntax, because a
        // replacement is several lines and a ref is one. Parsing must not
        // invent one from a note that happens to look like code.
        let named = parse("src/batch.ts:140-148 pending -= 1;").expect("parses");
        assert_eq!(named.after, None);
        assert_eq!(named.note.as_deref(), Some("pending -= 1;"));
    }

    fn named(argument: &str) -> Named {
        parse(argument).expect("this argument parses")
    }

    #[test]
    fn a_file_a_range_and_a_note() {
        let got = named("src/batch.ts:140-148 decremented *twice*");
        assert_eq!(got.file, PathBuf::from("src/batch.ts"));
        assert_eq!(got.range, LineRange::new(140, 148));
        assert_eq!(got.note.as_deref(), Some("decremented *twice*"));
    }

    #[test]
    fn one_number_is_one_line() {
        assert_eq!(named("a.rs:12").range, LineRange::new(12, 12));
    }

    #[test]
    fn a_note_is_optional() {
        assert_eq!(named("a.rs:1-2").note, None);
    }

    #[test]
    fn a_path_may_have_colons_in_it() {
        // Read from the right, or a Windows path loses its drive letter and a
        // ref points at a file nobody has.
        let got = named(r"C:\src\batch.ts:140-148");
        assert_eq!(got.file, PathBuf::from(r"C:\src\batch.ts"));
        assert_eq!(got.range, LineRange::new(140, 148));
    }

    #[test]
    fn a_path_may_have_spaces_in_it() {
        // The note starts after the range, not at the first space, or a file
        // in `Design Notes/` cannot be pointed at at all.
        let cases = [
            (
                "docs/Design Notes.md:4-9 why",
                "docs/Design Notes.md",
                LineRange::new(4, 9),
                Some("why"),
            ),
            (
                "My Docs/a.rs:12",
                "My Docs/a.rs",
                LineRange::single(12),
                None,
            ),
            (
                r"C:\My Src\a.rs:3 see b.rs:12",
                r"C:\My Src\a.rs",
                LineRange::single(3),
                Some("see b.rs:12"),
            ),
            // Whatever the reader takes as a line number ends the range too.
            (
                "a.rs:+3 see b.rs:12",
                "a.rs",
                LineRange::single(3),
                Some("see b.rs:12"),
            ),
            (
                "a.rs:\t3-5\t see b.rs:12",
                "a.rs",
                LineRange::new(3, 5),
                Some("see b.rs:12"),
            ),
        ];
        for (argument, file, range, note) in cases {
            let got = named(argument);
            assert_eq!(got.file, PathBuf::from(file), "{argument}");
            assert_eq!(got.range, range, "{argument}");
            assert_eq!(got.note.as_deref(), note, "{argument}");
        }
    }

    #[test]
    fn a_note_may_have_colons_in_it_too() {
        let got = named("a.rs:9 note: this one");
        assert_eq!(got.file, PathBuf::from("a.rs"));
        assert_eq!(got.note.as_deref(), Some("note: this one"));
    }

    #[test]
    fn a_backwards_range_is_corrected_rather_than_refused() {
        // The same forgiveness the model has everywhere else: an agent that
        // wrote the numbers the other way round meant the lines between them.
        assert_eq!(named("a.rs:20-10").range, LineRange::new(10, 20));
    }

    #[test]
    fn what_is_not_a_ref_is_said_plainly() {
        assert!(parse("src/batch.ts").is_err(), "no range");
        assert!(parse("src/batch.ts:many").is_err(), "not a number");
        assert!(parse(":10-20").is_err(), "no file");
    }
}
