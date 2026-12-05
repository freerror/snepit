use super::*;

fn snippet(body: &str, expand_on_copy: bool) -> Snippet {
    Snippet {
        body: body.into(),
        expand_on_copy,
        ..Default::default()
    }
}

#[test]
fn old_tagged_snapshots_remain_readable_without_enabling_expansion() -> Result<()> {
    let mut old = serde_json::to_value(snippet("{% include \"3\" %}", true))?;
    old.as_object_mut().unwrap().remove("expand_on_copy");
    old["tags"] = serde_json::json!(["template"]);
    let item: Snippet = serde_json::from_value(old)?;
    assert!(item.tags.contains("template"));
    assert_eq!(
        CopyMode::for_snippet(1, &item).render(&Collection::default(), &item.body)?,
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
fn invalid_references_are_atomic_errors() {
    let mut data = Collection::default();
    data.snippets
        .insert(2, snippet("{% include \"1\" %}", true));
    data.snippets
        .insert(1, snippet("{% include \"2\" %}", true));
    for (body, reason) in [
        ("prefix {% include \"1\" %}", "Circular"),
        ("prefix {% include \"2\" %}", "Circular"),
        ("prefix {% include \"3\" %}", "missing snippet 3"),
        ("prefix {% include \"/etc/passwd\" %}", "decimal"),
        ("prefix {% include", "Invalid template"),
        ("prefix {{ user }}", "only literal text"),
        ("{%- include \"1\" %}", "only literal text"),
    ] {
        let error = CopyMode::Template(1).render(&data, body).unwrap_err();
        assert!(error.to_string().contains(reason), "{error}");
    }
}

#[test]
fn expansion_is_bounded_even_for_empty_includes() {
    let mut data = Collection::default();
    data.snippets.insert(1, snippet("", false));
    let render = |data: &Collection, body: &str| {
        CopyMode::Template(100)
            .render(data, body)
            .unwrap_err()
            .to_string()
    };
    let inc = "{% include \"1\" %}";
    assert!(render(&data, &inc.repeat(1025)).contains("1024"));
    data.snippets.get_mut(&1).unwrap().body = "x".repeat(BYTE_LIMIT);
    assert!(render(&data, &format!("x{inc}")).contains("4 MiB"));
    for id in 1..40 {
        data.snippets.insert(
            id,
            snippet(&format!("{{% include \"{}\" %}}", id + 1), true),
        );
    }
    assert!(render(&data, inc).contains("nesting"));
}
