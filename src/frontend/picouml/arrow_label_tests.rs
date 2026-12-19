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
    let src = "@startpicouml\nnote left of A\na => b\nc <= d\nend note\nA => B : ok\n@endpicouml\n";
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
    let src = "@startpicouml\ntitle Login\nref over A : r\ncaption c\nA => B : ok\n@endpicouml\n";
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
