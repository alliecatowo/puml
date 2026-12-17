//! The spelling accepted in themes is part of the public style API.
use puml::ast::style::{PName, SName, SelectorSegment, StyleValue};
use puml::parser::style_block::parse_style_block_body;

#[test]
fn theme_selectors_resolve_without_case_or_java_keyword_escapes() {
    // These names double as the canonical theme spelling. Trailing underscores
    // escape reserved words in the enum, but are optional in a theme.
    use SName::*;
    for expected in [
        Action,
        ActivationBox,
        Activity,
        ActivityBar,
        ActivityDiagram,
        Actor,
        Agent,
        Analog,
        Archimate,
        Arrow,
        Artifact,
        Binary,
        Body,
        Boundary,
        Box,
        Boxless,
        Business,
        Caption,
        Card,
        Cardinality,
        Circle,
        ClassDiagram,
        Class_,
        Clickable,
        Cloud,
        Closed,
        Collection,
        Collections,
        Component,
        Composite,
        Robust,
        ChenAttribute,
        ChenEerDiagram,
        ChenEntity,
        ChenRelationship,
        Concise,
        Clock,
        ComponentDiagram,
        ConstraintArrow,
        Control,
        Database,
        Day,
        Delay,
        Description,
        Destroy,
        Diamond,
        Document,
        Ebnf,
        Element,
        Entity,
        End,
        Start,
        Stop,
        File,
        FilesDiagram,
        Folder,
        Footer,
        Frame,
        GanttDiagram,
        Generic,
        Goto_,
        Group,
        GroupHeader,
        Header,
        Hexagon,
        Highlight,
        Hnote,
        Interface_,
        Json,
        JsonDiagram,
        GitDiagram,
        Label,
        LeafNode,
        Legend,
        LifeLine,
        Mainframe,
        Map,
        Milestone,
        MindmapDiagram,
        Month,
        Name,
        Network,
        Newpage,
        Node,
        Note,
        NwdiagDiagram,
        PacketdiagDiagram,
        ObjectDiagram,
        Object,
        Package_,
        Participant,
        Partition,
        Person,
        Port,
        Process,
        Qualified,
        Queue,
        Rectangle,
        Reference,
        ReferenceHeader,
        Regex,
        Requirement,
        Rnote,
        Root,
        RootNode,
        SaltDiagram,
        Separator,
        SequenceDiagram,
        Server,
        Stack,
        StateDiagram,
        State,
        StateBody,
        Stereotype,
        Storage,
        Swimlane,
        Task,
        Timegrid,
        Timeline,
        TimingDiagram,
        Title,
        Undone,
        Unstarted,
        Usecase,
        VerticalSeparator,
        Year,
        VisibilityIcon,
        Private_,
        Protected_,
        Public_,
        IeMandatory,
        Spot,
        SpotAnnotation,
        SpotInterface,
        SpotEnum,
        SpotProtocol,
        SpotStruct,
        SpotEntity,
        SpotException,
        SpotClass,
        SpotAbstractClass,
        SpotMetaClass,
        SpotStereotype,
        SpotDataClass,
        SpotRecord,
        WbsDiagram,
        YamlDiagram,
        ChartDiagram,
        Bar,
        Line,
        Area,
        Scatter,
        Axis,
        HAxis,
        VAxis,
        Grid,
        Annotation,
    ] {
        let name = format!("{expected:?}");
        assert_eq!(SName::retrieve(&name), Some(expected));
        assert_eq!(
            SName::retrieve(&name.trim_end_matches('_').to_uppercase()),
            Some(expected)
        );
    }
    assert_eq!(SName::retrieve("sequence_Diagram"), Some(SequenceDiagram));
    assert_eq!(SName::retrieve("class-diagram"), None);
}

#[test]
fn property_aliases_resolve_to_the_same_cascade_keys() {
    use PName::*;
    for property in [
        Shadowing,
        FontName,
        FontColor,
        FontSize,
        FontStyle,
        FontWeight,
        BackgroundColor,
        RoundCorner,
        LineThickness,
        DiagonalCorner,
        HyperLinkColor,
        HyperlinkUnderlineStyle,
        HyperlinkUnderlineThickness,
        HeadColor,
        LineColor,
        LineStyle,
        Padding,
        Margin,
        MaximumWidth,
        MinimumWidth,
        ExportedName,
        Image,
        HorizontalAlignment,
        ShowStereotype,
        ImagePosition,
        MarkerShape,
        MarkerSize,
        MarkerColor,
        BarWidth,
        Width,
    ] {
        assert_eq!(PName::from_name(&format!("{property:?}")), Some(property));
    }
    for (alias, key) in [
        ("BackGroudColor", BackgroundColor),
        ("BorderThickness", LineThickness),
        ("BorderColor", LineColor),
        ("BorderRoundCorner", RoundCorner),
    ] {
        assert_eq!(PName::from_name(alias), Some(key));
    }
    assert_eq!(PName::from_name("Border"), None);
}

#[test]
fn parser_preserves_unknown_extensions_and_typed_values_for_the_compat_shim() {
    let (block, _) = parse_style_block_body(
        r#"
        customWidget {
            BorderColor #123456
            BorderThickness 1.25
            BorderRoundCorner 8.0
            FontStyle bold
            Padding 5 40
            CustomProperty future-value
        }
    "#,
    );
    let rule = &block.rules[0];
    assert_eq!(
        rule.selector_path[0].segments,
        [SelectorSegment::Unknown("customWidget".into())]
    );
    assert!(block.rules.iter().any(|rule| rule
        .unknown_properties
        .get("CustomProperty")
        .is_some_and(|s| s == "future-value")));
    for (key, typed, display) in [
        (
            PName::LineColor,
            StyleValue::Color("#123456".into()),
            "#123456",
        ),
        (PName::LineThickness, StyleValue::Number(1.25), "1.25"),
        (PName::RoundCorner, StyleValue::Number(8.0), "8"),
        (PName::FontStyle, StyleValue::Keyword("bold".into()), "bold"),
        (PName::Padding, StyleValue::Raw("5 40".into()), "5 40"),
    ] {
        let value = block
            .rules
            .iter()
            .find_map(|rule| rule.properties.get(&key))
            .unwrap();
        assert_eq!(value, &typed);
        assert_eq!(value.to_display_string(), display);
    }
}
