use super::{FrontendBuilder, FrontendResult};
use crate::{source::Span, Diagnostic};

pub(crate) fn adapt(source: &str) -> Result<FrontendResult, Diagnostic> {
    let mut out = FrontendBuilder::new();
    let mut saw_picouml_markers = false;
    let mut saw_uml_markers = false;
    let mut in_group_block = false;
    // A miss applies to the rest of this diagram. Remember it per block
    // kind so repeated unterminated openers cannot trigger quadratic scans.
    let mut missing_closers = Vec::new();
    let mut literal_block: Option<LiteralBlock> = None;
    let mut block_comment = BlockCommentState::default();
    let mut offset = 0usize;

    for line_with_ending in source.split_inclusive('\n') {
        let raw_line = line_with_ending.trim_end_matches(['\r', '\n']);
        let span = Span::new(offset, offset + raw_line.len());
        offset += line_with_ending.len();
        let line = strip_picouml_block_comments_from_line(raw_line, span, &mut block_comment);
        let trimmed = line.trim();

        if matches_prefixed_uml_marker(trimmed, "@startpicouml") {
            missing_closers.clear();
            saw_picouml_markers = true;
            let converted = replace_prefixed_marker(&line, "@startpicouml", "@startuml");
            out.push_line(converted, span);
            continue;
        }
        if matches_prefixed_uml_marker(trimmed, "@endpicouml") {
            missing_closers.clear();
            saw_picouml_markers = true;
            let converted = replace_prefixed_marker(&line, "@endpicouml", "@enduml");
            out.push_line(converted, span);
            continue;
        }
        if matches_prefixed_uml_marker(trimmed, "@startuml")
            || matches_prefixed_uml_marker(trimmed, "@enduml")
        {
            missing_closers.clear();
            saw_uml_markers = true;
        }

        // Multiline note/title/legend/header/footer/caption/ref bodies are
        // literal text; never translate arrows inside.
        if let Some(block) = literal_block {
            if ends_literal_block(block, trimmed) {
                literal_block = None;
            }
            out.push_line(line, span);
            continue;
        }
        if let Some(block) =
            starts_literal_block(trimmed).filter(|block| !missing_closers.contains(block))
        {
            if has_literal_block_close(&source[offset..], block) {
                literal_block = Some(block);
                out.push_line(line, span);
                continue;
            }
            missing_closers.push(block);
        }

        // Translate PicoUML-specific constructs.
        if let Some(converted) = adapt_picouml_line(trimmed, &mut in_group_block) {
            out.push_line(converted, span);
            continue;
        }

        out.push_line(line, span);
    }

    if let Some(span) = block_comment.start_span {
        return Err(Diagnostic::error_code(
            "E_PICOUML_BLOCK_COMMENT_UNTERMINATED",
            "unterminated PicoUML block comment `[/* ... */]`",
        )
        .with_span(span));
    }

    if saw_picouml_markers && saw_uml_markers {
        return Err(Diagnostic::error_code(
            "E_PICOUML_MARKER_MIXED",
            "picouml frontend does not allow mixing `@startpicouml/@endpicouml` with `@startuml/@enduml` markers",
        ));
    }

    Ok(out.finish())
}

#[derive(Debug, Default)]
struct BlockCommentState {
    start_span: Option<Span>,
}

/// Strip PicoUML block comments of the form `[/* ... */]` from a single line
/// while keeping the generated line mapped to the original source line.
fn strip_picouml_block_comments_from_line(
    line: &str,
    span: Span,
    state: &mut BlockCommentState,
) -> String {
    let mut out = String::with_capacity(line.len());
    let mut cursor = 0usize;

    loop {
        if state.start_span.is_some() {
            if let Some(end) = line[cursor..].find("*/]") {
                cursor += end + "*/]".len();
                state.start_span = None;
                continue;
            }
            return out;
        }

        if let Some(start) = line[cursor..].find("[/*") {
            let absolute_start = cursor + start;
            out.push_str(&line[cursor..absolute_start]);
            cursor = absolute_start + "[/*".len();
            state.start_span = Some(span);
            if let Some(end) = line[cursor..].find("*/]") {
                cursor += end + "*/]".len();
                state.start_span = None;
                continue;
            }
            return out;
        }

        out.push_str(&line[cursor..]);
        return out;
    }
}

/// Adapt a single PicoUML content line to its PlantUML equivalent.
/// Returns `Some(converted)` if the line needed adaptation, `None` to pass through unchanged.
fn adapt_picouml_line(line: &str, in_group_block: &mut bool) -> Option<String> {
    // `=>` sync-call arrow: `A => B : msg`  →  `A -> B : msg <<sync>>`
    // `~>` async arrow:     `A ~> B : msg`  →  `A -> B : msg <<async>>`
    for (pico_arrow, plantuml_arrow, stereotype) in
        [("=>", "->", "<<sync>>"), ("~>", "->", "<<async>>")]
    {
        if let Some(converted) = adapt_picouml_arrow(line, pico_arrow, plantuml_arrow, stereotype) {
            return Some(converted);
        }
    }
    // Reverse aliases keep PicoUML's compact call notation symmetric:
    // `A <= B : msg` means `B -> A : msg <<sync>>`.
    // `A <~ B : msg` means `B -> A : msg <<async>>`.
    for (pico_arrow, plantuml_arrow, stereotype) in
        [("<=", "->", "<<sync>>"), ("<~", "->", "<<async>>")]
    {
        if let Some(converted) =
            adapt_picouml_reverse_arrow(line, pico_arrow, plantuml_arrow, stereotype)
        {
            return Some(converted);
        }
    }

    // `note left A : text`  →  `note left of A : text`
    // `note right A : text`  →  `note right of A : text`
    if let Some(converted) = adapt_picouml_note(line) {
        return Some(converted);
    }

    // `group X / Y`  →  `group X\nY` (the label part after `/` is extra context)
    // `end` inside such a block is already valid PlantUML; we close our tracking.
    if let Some(converted) = adapt_picouml_group(line, in_group_block) {
        return Some(converted);
    }

    None
}

/// Find a shorthand arrow only in the part of the line before the label colon,
/// so arrow-like text in labels, notes and titles is preserved.
fn find_arrow_before_label(line: &str, arrow: &str) -> Option<usize> {
    let head_end = find_label_colon(line).unwrap_or(line.len());
    line[..head_end].find(arrow)
}

/// Index of the first `:` that is not inside a double-quoted name.
fn find_label_colon(s: &str) -> Option<usize> {
    let mut in_quote = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            ':' if !in_quote => return Some(i),
            _ => {}
        }
    }
    None
}

/// Split `rest` into (endpoint, optional label) at the first unquoted `:`.
fn split_label(rest: &str) -> (&str, Option<&str>) {
    match find_label_colon(rest) {
        Some(i) => (rest[..i].trim(), Some(rest[i + 1..].trim())),
        None => (rest.trim(), None),
    }
}

/// A participant endpoint is a single plain token or a fully quoted name.
fn is_endpoint(s: &str) -> bool {
    if let Some(inner) = s.strip_prefix('"') {
        return !inner.is_empty()
            && inner.ends_with('"')
            && !inner[..inner.len() - 1].contains('"');
    }
    !s.contains(char::is_whitespace) && !s.contains('"') && !s.contains("->") && !s.contains("<-")
}

/// True for a note header that opens a multiline body (no inline `:` text).
fn starts_note_block(trimmed: &str) -> bool {
    if find_label_colon(trimmed).is_some() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut words = lower.split_whitespace();
    matches!(words.next(), Some("note" | "hnote" | "rnote"))
        && matches!(
            words.next(),
            Some("left" | "right" | "over" | "top" | "bottom")
        )
}

/// A multiline block whose body the parser keeps as literal text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiteralBlock {
    Note,
    /// `title`/`legend`/`header`/`footer`/`caption`, closed by `end <key>` or `end<key>`.
    Keyword(&'static str),
    Ref,
}

fn starts_literal_block(trimmed: &str) -> Option<LiteralBlock> {
    if starts_note_block(trimmed) {
        return Some(LiteralBlock::Note);
    }
    if let Some(key) = starts_keyword_block(trimmed) {
        return Some(LiteralBlock::Keyword(key));
    }
    starts_ref_block(trimmed).then_some(LiteralBlock::Ref)
}

fn ends_literal_block(block: LiteralBlock, trimmed: &str) -> bool {
    match block {
        LiteralBlock::Note => ends_note_block(trimmed),
        LiteralBlock::Keyword(key) => {
            trimmed.eq_ignore_ascii_case(&format!("end {key}"))
                || trimmed.eq_ignore_ascii_case(&format!("end{key}"))
        }
        LiteralBlock::Ref => trimmed.eq_ignore_ascii_case("end ref"),
    }
}

/// The parser only treats a block as multiline when its closer exists, so an
/// unterminated opener must not swallow the remaining lines of the diagram.
fn has_literal_block_close(rest: &str, block: LiteralBlock) -> bool {
    for raw in rest.lines() {
        let trimmed = raw.trim();
        if ends_literal_block(block, trimmed) {
            return true;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("@endpicouml") || lower.starts_with("@enduml") {
            return false;
        }
    }
    false
}

/// Mirrors the openers accepted by `parser::multiline::parse_multiline_keyword_block`.
fn starts_keyword_block(trimmed: &str) -> Option<&'static str> {
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "title" => return Some("title"),
        "header" | "left header" | "center header" | "right header" => return Some("header"),
        "footer" | "left footer" | "center footer" | "right footer" => return Some("footer"),
        "caption" => return Some("caption"),
        "legend" => return Some("legend"),
        _ => {}
    }
    let pos = lower.strip_prefix("legend ")?;
    (!pos.trim().is_empty()
        && pos
            .split_whitespace()
            .all(|t| matches!(t, "left" | "right" | "center" | "top" | "bottom")))
    .then_some("legend")
}

/// True for a `ref <participants>` header that opens a multiline body (no inline `:` text).
fn starts_ref_block(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("ref ")
        && find_label_colon(trimmed).is_none()
        && !trimmed["ref ".len()..].trim().is_empty()
}

fn ends_note_block(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    let mut words = lower.split_whitespace();
    matches!(
        (words.next(), words.next(), words.next()),
        (Some("end"), Some("note" | "hnote" | "rnote"), None)
            | (Some("endnote" | "endhnote" | "endrnote"), None, None)
    )
}

/// Convert PicoUML custom arrow syntax to PlantUML with stereotype suffix.
fn adapt_picouml_arrow(
    line: &str,
    pico_arrow: &str,
    plantuml_arrow: &str,
    stereotype: &str,
) -> Option<String> {
    // We require ` : ` to distinguish an arrow with label.  The arrow may appear with or without label.
    let arrow_idx = find_arrow_before_label(line, pico_arrow)?;
    let before = &line[..arrow_idx];
    let after = &line[arrow_idx + pico_arrow.len()..];

    // Validate rough arrow-line shape: `A => B` or `A => B : msg`
    let from = before.trim();
    if from.is_empty() || !is_endpoint(from) {
        return None;
    }

    let (to, label) = split_label(after);

    if to.is_empty() || !is_endpoint(to) {
        return None;
    }

    Some(if let Some(lbl) = label {
        format!("{from} {plantuml_arrow} {to} : {lbl} {stereotype}")
    } else {
        format!("{from} {plantuml_arrow} {to} : {stereotype}")
    })
}

/// Convert reverse PicoUML custom arrow syntax to PlantUML with stereotype suffix.
fn adapt_picouml_reverse_arrow(
    line: &str,
    pico_arrow: &str,
    plantuml_arrow: &str,
    stereotype: &str,
) -> Option<String> {
    let arrow_idx = find_arrow_before_label(line, pico_arrow)?;
    let before = &line[..arrow_idx];
    let after = &line[arrow_idx + pico_arrow.len()..];
    let to = before.trim();
    if to.is_empty() || !is_endpoint(to) {
        return None;
    }

    let (from, label) = split_label(after);
    if from.is_empty() || !is_endpoint(from) {
        return None;
    }

    Some(if let Some(lbl) = label {
        format!("{from} {plantuml_arrow} {to} : {lbl} {stereotype}")
    } else {
        format!("{from} {plantuml_arrow} {to} : {stereotype}")
    })
}

/// Convert `note left A : text` / `note right A : text` to `note left of A : text`.
fn adapt_picouml_note(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    if lower.starts_with("note over ") {
        let rest = &line["note over ".len()..];
        let (target, text) = rest.split_once(':')?;
        let target = target.trim();
        let text = text.trim();
        if target.is_empty() || text.is_empty() {
            return None;
        }
        return Some(format!("note over {target}: {text}"));
    }
    if lower.starts_with("note ") {
        let rest = &line["note ".len()..];
        let (target, text) = rest.split_once(':')?;
        let target = target.trim();
        let text = text.trim();
        if target.is_empty() || text.is_empty() || !target.contains(',') {
            return None;
        }
        return Some(format!("note over {target}: {text}"));
    }
    let suffix = if lower.starts_with("note left ") {
        Some(("left", &line["note left ".len()..]))
    } else if lower.starts_with("note right ") {
        Some(("right", &line["note right ".len()..]))
    } else {
        None
    }?;

    let (side, rest) = suffix;
    // If it's already `note left of` or `note right of`, don't double-convert.
    let rest_lower = rest.to_ascii_lowercase();
    if rest_lower.starts_with("of ") || rest_lower.starts_with("of\t") {
        return None;
    }

    let (target, text) = rest.split_once(':')?;
    let target = target.trim();
    let text = text.trim();
    if target.is_empty() || text.is_empty() {
        return None;
    }

    Some(format!("note {side} of {target} : {text}"))
}

/// Convert `group X / Y` to `group X` (with `Y` appended as a newline in the label).
fn adapt_picouml_group(line: &str, in_group_block: &mut bool) -> Option<String> {
    let lower = line.to_ascii_lowercase();

    if lower == "end" && *in_group_block {
        *in_group_block = false;
        return Some("end".to_string());
    }

    if !lower.starts_with("group ") {
        return None;
    }

    let rest = &line["group ".len()..].trim();
    if rest.is_empty() {
        return None;
    }

    *in_group_block = true;

    // Split on ` / ` to get label parts.
    if let Some((main_label, extra)) = rest.split_once(" / ") {
        let main = main_label.trim();
        let extra = extra.trim();
        if extra.is_empty() {
            Some(format!("group {main}"))
        } else {
            // Encode the extra label part as a newline in the group label.
            Some(format!("group {main}\\n{extra}"))
        }
    } else {
        // No slash, pass through as-is (the `group X` form is already valid PlantUML).
        None
    }
}

fn replace_prefixed_marker(line: &str, marker: &str, replacement: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let marker_len = marker.len();
    if !lower.trim_start().starts_with(marker) {
        return line.to_string();
    }
    let leading_ws = line.len() - line.trim_start().len();
    let rest_start = leading_ws + marker_len;
    let mut out = String::new();
    out.push_str(&line[..leading_ws]);
    out.push_str(replacement);
    out.push_str(line.get(rest_start..).unwrap_or_default());
    out
}

fn matches_prefixed_uml_marker(line: &str, marker: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let marker_len = marker.len();
    if !lower.starts_with(marker) {
        return false;
    }
    let rest = &line[marker_len..];
    rest.is_empty() || rest.starts_with(char::is_whitespace)
}

#[cfg(test)]
mod arrow_label_tests {
    use super::{adapt, adapt_picouml_line};

    fn line(l: &str) -> Option<String> {
        adapt_picouml_line(l, &mut false)
    }

    #[test]
    fn preserves_arrow_text_in_labels_notes_and_titles() {
        assert_eq!(line("A -> B : x => y"), None);
        assert_eq!(line("A -> B : x <= y"), None);
        assert_eq!(line("A -> B : x ~> y"), None);
        assert_eq!(line("A -> B : x <~ y"), None);
        assert_eq!(line("note left of A : a => b"), None);
        assert_eq!(line("title a => b"), None);
        assert_eq!(line("title a <= b"), None);
        let note = line("note over A,B : a <= b").expect("note adapted");
        assert!(note.contains("a <= b"), "{note}");
    }

    #[test]
    fn translates_shorthand_and_keeps_arrow_like_label() {
        assert_eq!(
            line("A => B : x => y"),
            Some("A -> B : x => y <<sync>>".into())
        );
        assert_eq!(
            line("A <= B : x <= y"),
            Some("B -> A : x <= y <<sync>>".into())
        );
        assert_eq!(
            line("A ~> B : x ~> y"),
            Some("A -> B : x ~> y <<async>>".into())
        );
        assert_eq!(
            line("A <~ B : x <~ y"),
            Some("B -> A : x <~ y <<async>>".into())
        );
        assert_eq!(line("A => B"), Some("A -> B : <<sync>>".into()));
        assert_eq!(line("A ~> B"), Some("A -> B : <<async>>".into()));
    }

    #[test]
    fn handles_quoted_endpoints() {
        assert_eq!(
            line("\"Web Server\" => DB : q"),
            Some("\"Web Server\" -> DB : q <<sync>>".into())
        );
        assert_eq!(
            line("\"A:B\" => C : x => y"),
            Some("\"A:B\" -> C : x => y <<sync>>".into())
        );
        assert_eq!(line("\" => B"), None);
    }

    #[test]
    fn multiline_note_body_is_literal() {
        let src =
            "@startpicouml\nnote left of A\na => b\nc <= d\nend note\nA => B : ok\n@endpicouml\n";
        let out = adapt(src).expect("adapt");
        let text = out.source;
        assert!(text.contains("a => b"), "{text}");
        assert!(text.contains("c <= d"), "{text}");
        assert!(text.contains("A -> B : ok <<sync>>"), "{text}");
    }

    #[test]
    fn multiline_keyword_and_ref_bodies_are_literal() {
        for (open, close) in [
            ("title", "end title"),
            ("legend", "end legend"),
            ("legend right top", "endlegend"),
            ("header", "end header"),
            ("left footer", "end footer"),
            ("caption", "endcaption"),
            ("Title", "END TITLE"),
            ("title", "endtitle"),
            ("center header", "endheader"),
            ("footer", "End Footer"),
            ("ref over A, B", "end ref"),
            ("REF over A", "END REF"),
        ] {
            let src = format!(
                "@startpicouml\n{open}\nLogin => Dashboard\nx <~ y\n{close}\nA => B : ok\n@endpicouml\n"
            );
            let text = adapt(&src).expect("adapt").source;
            assert!(text.contains("\nLogin => Dashboard\n"), "{open}: {text}");
            assert!(text.contains("\nx <~ y\n"), "{open}: {text}");
            assert!(!text.contains("<<async>>"), "{open}: {text}");
            assert!(text.contains("A -> B : ok <<sync>>"), "{open}: {text}");
        }
    }

    #[test]
    fn single_line_keywords_do_not_open_literal_blocks() {
        let src =
            "@startpicouml\ntitle Login\nref over A : r\ncaption c\nA => B : ok\n@endpicouml\n";
        let text = adapt(src).expect("adapt").source;
        assert!(text.contains("A -> B : ok <<sync>>"), "{text}");
    }

    #[test]
    fn closers_only_end_their_own_block_kind() {
        let src = "@startpicouml\ntitle\nend note\nx => y\nend title\nnote left of A\nend title\np => q\nend note\nA => B : ok\n@endpicouml\n";
        let text = adapt(src).expect("adapt").source;
        assert!(text.contains("\nx => y\n"), "{text}");
        assert!(text.contains("\np => q\n"), "{text}");
        assert!(text.contains("A -> B : ok <<sync>>"), "{text}");
    }

    #[test]
    fn missing_closers_are_local_to_one_diagram() {
        let src = "@startpicouml\ntitle\ntitle\nA => B : ok\n@endpicouml\n@startpicouml\ntitle\nx => y\nend title\n@endpicouml\n";
        let text = adapt(src).expect("adapt").source;
        assert!(text.contains("A -> B : ok <<sync>>"), "{text}");
        assert!(text.contains("\nx => y\n"), "{text}");
    }

    #[test]
    fn unterminated_block_openers_do_not_swallow_later_lines() {
        for open in ["title", "legend", "header", "ref over A", "note left of A"] {
            let src = format!(
                "@startpicouml\n{open}\nA => B : ok\n@endpicouml\n@startpicouml\nC ~> D : x\nend title\n@endpicouml\n"
            );
            let text = adapt(&src).expect("adapt").source;
            assert!(text.contains("A -> B : ok <<sync>>"), "{open}: {text}");
            assert!(text.contains("C -> D : x <<async>>"), "{open}: {text}");
        }
    }
}
