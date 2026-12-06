//! Suppress a declaration's source line, never whitespace produced by an include or answer.
use askama_parser::Node;

fn text<'a>(body: &'a str, node: &Node<'_>) -> Option<&'a str> {
    if let Node::Lit(lit) = node {
        lit.span().as_infix_of(body)
    } else {
        None
    }
}

fn standalone(body: &str, nodes: &[Box<Node<'_>>], i: usize) -> bool {
    if !matches!(nodes[i].as_ref(), Node::Let(_)) {
        return false;
    }
    let left = i == 0
        || text(body, &nodes[i - 1]).is_some_and(|s| {
            let s = s.trim_end_matches([' ', '\t']);
            s.ends_with(['\r', '\n']) || (i == 1 && s.is_empty())
        });
    let right = i + 1 == nodes.len()
        || text(body, &nodes[i + 1]).is_some_and(|s| {
            let s = s.trim_start_matches([' ', '\t']);
            s.starts_with(['\r', '\n']) || (i + 2 == nodes.len() && s.is_empty())
        });
    left && right
}

pub(super) fn literal<'a>(
    body: &str,
    nodes: &[Box<Node<'_>>],
    i: usize,
    mut raw: &'a str,
) -> &'a str {
    if i > 0 && standalone(body, nodes, i - 1) {
        let rest = raw.trim_start_matches([' ', '\t']);
        raw = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix(['\n', '\r']))
            .unwrap_or(rest);
    }
    if i + 1 < nodes.len() && standalone(body, nodes, i + 1) {
        raw = raw.trim_end_matches([' ', '\t']);
    }
    raw
}
