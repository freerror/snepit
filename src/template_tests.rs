use super::*;

fn id(n: u128) -> Id {
    Id::from_u128(0x7d23d7f2_8e43_4bb4_8511_000000000000 + n)
}

fn snippet(body: &str, expand_on_copy: bool) -> Snippet {
    Snippet {
        body: body.into(),
        expand_on_copy,
        ..Default::default()
    }
}

#[test]
fn old_tagged_snapshots_remain_readable_without_enabling_expansion() -> Result<()> {
    let mut old = serde_json::to_value(snippet(
        "{% include \"7d23d7f2-8e43-4bb4-8511-000000000003\" %}",
        true,
    ))?;
    old.as_object_mut().unwrap().remove("expand_on_copy");
    old["tags"] = serde_json::json!(["template"]);
    let item: Snippet = serde_json::from_value(old)?;
    assert!(item.tags.contains("template"));
    assert_eq!(
        CopyMode::for_snippet(id(1), &item).render(&Collection::default(), &item.body)?,
        item.body
    );
    Ok(())
}

#[test]
fn copies_nested_current_bodies_but_never_interprets_plain_code() -> Result<()> {
    let mut data = Collection::default();
    let literal = data.add_snippet(snippet("<&> {{user}}\r\n", false));
    let directive = format!("{{% include \"{literal}\" %}}");
    let nested = data.add_snippet(snippet(&directive, true));
    let root = format!("\t{{% include \"{nested}\" %}} | {directive}\r\n");
    let id = data.add_snippet(snippet(&root, true));
    let mode = CopyMode::for_snippet(id, &data.snippets[&id]);
    assert_eq!(
        mode.render(&data, &root)?,
        "\t<&> {{user}}\r\n | <&> {{user}}\r\n\r\n"
    );
    data.snippets.get_mut(&literal).unwrap().body = "改".into();
    assert_eq!(mode.render(&data, &root)?, "\t改 | 改\r\n");
    assert_eq!(data.snippets[&id].body, root);
    assert_eq!(CopyMode::Literal.render(&data, &directive)?, directive);
    Ok(())
}

#[test]
fn key_actions_only_expand_for_typing() -> Result<()> {
    let mut data = Collection::default();
    data.snippets
        .insert(id(2), snippet("{{ tab() }}{{ enter() }}", true));
    data.snippets.insert(id(3), snippet("{{ tab() }}", false));
    let plan = RenderPlan::prepare(
        &data,
        id(1),
        concat!(
            "{% let x = input(\"Field\", true) %}{{ x }}\t\r\n",
            "{% include \"7d23d7f2-8e43-4bb4-8511-000000000002\" %}{% include \"7d23d7f2-8e43-4bb4-8511-000000000003\" %}\r{{ enter() }}\n",
        ),
    )?;
    let answers = ["{{ enter() }}".to_owned()];
    assert_eq!(plan.render(&answers)?, "{{ enter() }}\t\r\n{{ tab() }}\r\n");
    assert_eq!(
        plan.render_for_typing(&answers)?,
        "{{ enter() }}\t\r\n\t\r\n{{ tab() }}\r\r\n\n"
    );
    for invalid in ["{{ tab(1) }}", "{{ escape() }}"] {
        assert!(RenderPlan::prepare(&data, id(1), invalid).is_err());
    }
    Ok(())
}

#[test]
fn invalid_references_are_atomic_errors() {
    let mut data = Collection::default();
    data.snippets.insert(
        id(2),
        snippet(
            "{% include \"7d23d7f2-8e43-4bb4-8511-000000000001\" %}",
            true,
        ),
    );
    data.snippets.insert(
        id(1),
        snippet(
            "{% include \"7d23d7f2-8e43-4bb4-8511-000000000002\" %}",
            true,
        ),
    );
    for (body, reason) in [
        (
            "prefix {% include \"7d23d7f2-8e43-4bb4-8511-000000000001\" %}",
            "Circular",
        ),
        (
            "prefix {% include \"7d23d7f2-8e43-4bb4-8511-000000000002\" %}",
            "Circular",
        ),
        (
            "prefix {% include \"7d23d7f2-8e43-4bb4-8511-000000000003\" %}",
            "missing snippet 7d23d7f2-8e43-4bb4-8511-000000000003",
        ),
        ("prefix {% include \"/etc/passwd\" %}", "UUID"),
        ("prefix {% include", "Invalid template"),
        ("prefix {{ user }}", "unknown name"),
        (
            "{%- include \"7d23d7f2-8e43-4bb4-8511-000000000001\" %}",
            "unsupported",
        ),
    ] {
        let error = CopyMode::Template(id(1)).render(&data, body).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn one_clock_and_local_constants_across_includes() -> Result<()> {
    let mut data = Collection::default();
    data.snippets.insert(
        id(2),
        snippet(r#"{% let x = "child" %}{{ x }}|{{ now }}"#, true),
    );
    let root = r#"{% let x = "root" %}{{ now }}|{% include "7d23d7f2-8e43-4bb4-8511-000000000002" %}|{{ x }}|{{ today }}"#;
    let text = CopyMode::Template(id(1)).render(&data, root)?;
    let fields: Vec<_> = text.split('|').collect();
    let stamp = fields[0];
    assert_eq!(stamp.len(), 15);
    assert_eq!(&stamp[8..9], "T");
    let today = format!("{}-{}-{}", &stamp[..4], &stamp[6..8], &stamp[4..6]);
    assert_eq!(fields, [stamp, "child", stamp, "root", &today]);
    Ok(())
}

#[test]
fn only_standalone_declarations_lose_their_line() -> Result<()> {
    let data = Collection::default();
    let decl = r#"{% let x = "v" %}"#;
    for newline in ["\n", "\r\n"] {
        let body = format!(
            " \t{decl} {newline}\t{{% let a = input(\"A\", false) %}}{newline}{newline}  {{{{ x }}}} {{{{ a }}}}{newline}"
        );
        assert_eq!(
            RenderPlan::prepare(&data, id(1), &body)?.render(&["b".into()])?,
            format!("{newline}  v b{newline}")
        );
        for (body, expected) in [
            (format!("A {decl} {newline}B"), format!("A  {newline}B")),
            (format!("A{newline}  {decl}  "), format!("A{newline}")),
            (format!("  {decl} B"), "   B".into()),
        ] {
            assert_eq!(CopyMode::Template(id(1)).render(&data, &body)?, expected);
        }
    }
    Ok(())
}

#[test]
fn inputs_are_ordered_deduplicated_and_literal() -> Result<()> {
    let mut data = Collection::default();
    let child = r#"{% let arg = input("Argument", true) %}{{ arg }}"#;
    data.snippets.insert(id(2), snippet(child, true));
    data.snippets.insert(id(3), snippet("{{ arg }}", true));
    let body = r#"{% include "7d23d7f2-8e43-4bb4-8511-000000000002" %}{% let opt = input("Extra", false) %}{% let flag = input("Flag", true, "-v") %} {{ opt }} {{ flag }} {% include "7d23d7f2-8e43-4bb4-8511-000000000002" %}{% include "7d23d7f2-8e43-4bb4-8511-000000000003" %}"#;
    let plan = RenderPlan::prepare(&data, id(1), body)?;
    assert_eq!(
        plan.inputs()
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>(),
        ["arg", "opt", "flag"]
    );
    assert!(plan.render(&[]).is_err());
    assert!(
        plan.render(&[String::new(), String::new(), String::new()])
            .is_err()
    );
    let value = "{{ today }} $x &\"";
    assert_eq!(
        plan.render(&[value.into(), String::new(), String::new()])?,
        format!("{value}  -v {value}{value}")
    );
    assert!(
        plan.render(&["x".repeat(BYTE_LIMIT / 2), String::new(), String::new()])
            .is_err()
    );
    assert!(
        RenderPlan::prepare(
            &data,
            id(1),
            r#"{% include "7d23d7f2-8e43-4bb4-8511-000000000002" %}{% let arg = input("Other", false) %}"#
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn expansion_is_bounded_even_for_empty_includes() {
    let mut data = Collection::default();
    data.snippets.insert(id(1), snippet("", false));
    let render = |data: &Collection, body: &str| {
        CopyMode::Template(id(100))
            .render(data, body)
            .unwrap_err()
            .to_string()
    };
    let inc = "{% include \"7d23d7f2-8e43-4bb4-8511-000000000001\" %}";
    assert!(render(&data, &inc.repeat(1025)).contains("1024"));
    data.snippets.get_mut(&id(1)).unwrap().body = "x".repeat(BYTE_LIMIT);
    assert!(render(&data, &format!("x{inc}")).contains("4 MiB"));
    for n in 1..40 {
        data.snippets.insert(
            id(n),
            snippet(&format!("{{% include \"{}\" %}}", id(n + 1)), true),
        );
    }
    assert!(render(&data, inc).contains("nesting"));
}
