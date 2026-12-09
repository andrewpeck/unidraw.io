//! Label text: HTML stripping, entity decoding and word wrapping.

/// Turn a cell value into plain lines, stripping HTML when the cell has `html=1` and
/// simplifying math when the page has `math=1`.
pub fn label_lines(value: &str, html: bool, math: bool) -> Vec<String> {
    let plain = if html {
        html_to_text(value)
    } else {
        value.to_string()
    };
    let plain = if math { strip_math(&plain) } else { plain };
    let lines: Vec<String> = plain.lines().map(|l| l.trim().to_string()).collect();
    let first = lines.iter().position(|l| !l.is_empty());
    let last = lines.iter().rposition(|l| !l.is_empty());
    match (first, last) {
        (Some(f), Some(l)) => lines[f..=l].to_vec(),
        _ => Vec::new(),
    }
}

/// Drop tags (turning `<br>` and block elements into line breaks) and decode entities.
/// Content of invisible elements (`font-size: 0px`, `display: none`) is skipped.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut hidden: Vec<bool> = Vec::new();
    let visible = |stack: &[bool]| !stack.last().copied().unwrap_or(false);
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        if visible(&hidden) {
            out.push_str(&rest[..start].replace('\n', " "));
        }
        let Some(len) = rest[start..].find('>') else {
            // A `<` that opens no tag is just text.
            if visible(&hidden) {
                out.push_str(&rest[start..].replace('\n', " "));
            }
            rest = "";
            break;
        };
        let tag = &rest[start + 1..start + len];
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        let void = matches!(
            name.as_str(),
            "br" | "img" | "hr" | "input" | "meta" | "wbr"
        );
        if closing && !void {
            hidden.pop();
        } else if !closing && !void && !tag.ends_with('/') {
            let hides = !visible(&hidden) || hides_content(tag);
            hidden.push(hides);
        }
        let block = matches!(
            name.as_str(),
            "div" | "p" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        );
        let breaks = name == "br" || (block && !closing && !out.is_empty() && !out.ends_with('\n'));
        if breaks && visible(&hidden) {
            out.push('\n');
        }
        rest = &rest[start + len + 1..];
    }
    if visible(&hidden) {
        out.push_str(&rest.replace('\n', " "));
    }
    decode_entities(&out)
}

/// Whether a tag's inline style makes its content invisible.
fn hides_content(tag: &str) -> bool {
    let compact: String = tag
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    [
        "font-size:0px",
        "font-size:0;",
        "font-size:0\"",
        "display:none",
    ]
    .iter()
    .any(|needle| compact.contains(needle))
}

/// Replace math spans (`` `...` ``, `$$...$$`, `\(...\)`) with plain Unicode approximations.
pub fn strip_math(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let next = ["$$", "`", "\\("]
            .iter()
            .filter_map(|open| rest.find(open).map(|i| (i, *open)))
            .min();
        let Some((start, open)) = next else {
            break;
        };
        let close = if open == "\\(" { "\\)" } else { open };
        let body = start + open.len();
        let Some(len) = rest[body..].find(close) else {
            break;
        };
        out.push_str(&rest[..start]);
        out.push_str(&math_symbols(&rest[body..body + len]));
        rest = &rest[body + len + close.len()..];
    }
    out.push_str(rest);
    out
}

fn math_symbols(math: &str) -> String {
    let math = [
        ("->", "→"),
        ("<=", "≤"),
        (">=", "≥"),
        ("!=", "≠"),
        ("+-", "±"),
    ]
    .iter()
    .fold(math.to_string(), |acc, (from, to)| acc.replace(from, to));
    let mut out = String::new();
    let mut rest = math.as_str();
    while let Some(ch) = rest.chars().next() {
        let command = ch == '\\';
        let word_start = usize::from(command);
        let word_len = rest[word_start..]
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len() - word_start);
        if word_len == 0 {
            // A non-word escape such as `\,` or `\;` is spacing; skip it with its character.
            let escaped = rest[ch.len_utf8()..].chars().next().filter(|_| command);
            match ch {
                '{' | '}' => {}
                '\\' => out.push(' '),
                _ => out.push(ch),
            }
            rest = &rest[ch.len_utf8() + escaped.map_or(0, char::len_utf8)..];
            continue;
        }
        let word = &rest[word_start..word_start + word_len];
        match (command, word) {
            (true, "left" | "right") => {}
            _ => out.push_str(math_symbol(word).unwrap_or(word)),
        }
        rest = &rest[word_start + word_len..];
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn math_symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "times" | "xx" => "×",
        "cdot" => "·",
        "pm" => "±",
        "mp" => "∓",
        "div" => "÷",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "infty" | "oo" => "∞",
        "to" | "rightarrow" => "→",
        "leftarrow" => "←",
        "Rightarrow" => "⇒",
        "langle" => "⟨",
        "rangle" => "⟩",
        "sum" => "Σ",
        "prod" => "∏",
        "sqrt" => "√",
        "partial" => "∂",
        "nabla" => "∇",
        "ldots" | "cdots" => "…",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "phi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        _ => return None,
    })
}

fn decode_entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let decoded = after
            .find(';')
            .filter(|&end| end <= 10)
            .and_then(|end| entity(&after[..end]).map(|ch| (ch, end)));
        match decoded {
            Some((ch, end)) => {
                out.push(ch);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let code = match name.strip_prefix("#x").or(name.strip_prefix("#X")) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => name.strip_prefix('#')?.parse().ok(),
            };
            code.and_then(char::from_u32)
        }
    }
}

/// Greedy word wrap at spaces; like draw.io, words longer than `width` overflow.
pub fn wrap(lines: &[String], width: usize) -> Vec<String> {
    lines.iter().flat_map(|l| wrap_line(l, width)).collect()
}

fn wrap_line(line: &str, width: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in line.split_whitespace() {
        match out.last_mut() {
            Some(current) if current.chars().count() + 1 + word.chars().count() <= width => {
                current.push(' ');
                current.push_str(word);
            }
            _ => out.push(word.to_string()),
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html() {
        assert_eq!(
            html_to_text(
                "<b>Bold</b>&nbsp;x<br>two<div>three</div><div>four &amp;lt; &lt;5&gt;</div>"
            ),
            "Bold x\ntwo\nthree\nfour &lt; <5>"
        );
        assert_eq!(html_to_text("&#65;&#x42; & ;"), "AB & ;");
        assert_eq!(html_to_text("a <= b"), "a <= b");
        assert_eq!(html_to_text("x<b>y</b> 1 < 2"), "xy 1 < 2");
    }

    #[test]
    fn label_lines_trim_blank_edges() {
        assert_eq!(
            label_lines("\n a \n\n b \n", false, false),
            vec!["a", "", "b"]
        );
        assert_eq!(
            label_lines("<div><br></div>", true, false),
            Vec::<String>::new()
        );
    }

    #[test]
    fn wraps_words() {
        let lines = vec!["the quick brown fox".to_string(), String::new()];
        assert_eq!(wrap(&lines, 9), vec!["the quick", "brown fox", ""]);
        let long = vec!["a abcdefgh b".to_string()];
        assert_eq!(wrap(&long, 3), vec!["a", "abcdefgh", "b"]);
    }

    #[test]
    fn skips_hidden_html() {
        let html = r#"MDT_Rx<span style="color: rgba(0,0,0,0); font-size: 0px">%3CmxGraph<b>x</b></span> tail<br>next"#;
        assert_eq!(html_to_text(html), "MDT_Rx tail\nnext");
        assert_eq!(
            html_to_text(r#"a<div style="display:none">b</div><div>c</div>"#),
            "a\nc"
        );
    }

    #[test]
    fn simplifies_math() {
        assert_eq!(strip_math("`\\times 16`"), "× 16");
        assert_eq!(strip_math("GHZ `times 2`"), "GHZ × 2");
        assert_eq!(strip_math("$$\\left |+  \\right \\rangle$$"), "|+ ⟩");
        assert_eq!(strip_math("\\(\\alpha_{0} <= x\\) ok"), "α_0 ≤ x ok");
        assert_eq!(strip_math("no math $5"), "no math $5");
        assert_eq!(
            label_lines("<div>BSG `times 2`</div>", true, true),
            vec!["BSG × 2"]
        );
    }

    #[test]
    fn entities() {
        assert_eq!(
            decode_entities("&quot;q&quot; &apos;a&#39; &#x2192; &bogus; &"),
            "\"q\" 'a' → &bogus; &"
        );
        assert_eq!(decode_entities("&#xZZ; &#99999999;"), "&#xZZ; &#99999999;");
    }

    #[test]
    fn html_blocks_and_whitespace() {
        assert_eq!(html_to_text("<p>one</p><p>two</p>"), "one\ntwo");
        assert_eq!(html_to_text("<ul><li>a</li><li>b</li></ul>"), "a\nb");
        assert_eq!(html_to_text("soft\nwrap"), "soft wrap");
        assert_eq!(html_to_text("<img src='x'/>after<br/>"), "after\n");
        assert_eq!(
            html_to_text("<span style=\"display: none\">gone</span>kept"),
            "kept"
        );
        // Hidden content nests: everything inside a hidden element stays hidden.
        assert_eq!(
            html_to_text("<div style=\"font-size:0px\"><b>x</b><i>y</i></div>z"),
            "z"
        );
    }

    #[test]
    fn wrap_edge_cases() {
        assert_eq!(wrap(&[String::new()], 5), vec![""]);
        assert_eq!(
            wrap(&["  spaced   words  ".to_string()], 20),
            vec!["spaced words"]
        );
        assert_eq!(
            wrap(&["exactly five".to_string()], 7),
            vec!["exactly", "five"]
        );
        assert_eq!(wrap(&["a b c".to_string()], 0), vec!["a", "b", "c"]);
    }

    #[test]
    fn math_edge_cases() {
        assert_eq!(strip_math("$$\\unknown{x}$$"), "unknownx");
        assert_eq!(strip_math(r"`a\,b\;c`"), "a b c");
        assert_eq!(strip_math("`x -> y != z`"), "x → y ≠ z");
        assert_eq!(strip_math("`Delta + pi`"), "Δ + π");
        assert_eq!(strip_math("unclosed `math"), "unclosed `math");
        assert_eq!(strip_math("`\\é`"), "");
    }
}
