/// Extrae formato Markdown básico y el primer bloque de código cercado (` ```lang ... ``` `)
/// para mostrarlo de forma limpia y segura en la interfaz nativa Slint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedMessageParts {
    pub prose_text: String,
    pub has_code_block: bool,
    pub code_lang: String,
    pub code_body: String,
}

pub fn parse_markdown_message(raw: &str) -> FormattedMessageParts {
    if let Some(open_idx) = raw.find("```") {
        let after_open = &raw[open_idx + 3..];
        if let Some(newline_rel) = after_open.find('\n') {
            let lang = after_open[..newline_rel].trim().to_string();
            let rest = &after_open[newline_rel + 1..];
            if let Some(close_rel) = rest.find("```") {
                let code_raw = &rest[..close_rel];
                let code_body = code_raw
                    .strip_suffix("\r\n")
                    .or_else(|| code_raw.strip_suffix('\n'))
                    .unwrap_or(code_raw)
                    .to_string();
                let before = raw[..open_idx].trim();
                let after = rest[close_rel + 3..].trim();
                let mut prose = String::new();
                if !before.is_empty() {
                    prose.push_str(&format_inline_markdown(before));
                }
                if !after.is_empty() {
                    if !prose.is_empty() {
                        prose.push('\n');
                    }
                    prose.push_str(&format_inline_markdown(after));
                }
                return FormattedMessageParts {
                    prose_text: prose,
                    has_code_block: true,
                    code_lang: if lang.is_empty() {
                        "código".to_string()
                    } else {
                        lang
                    },
                    code_body,
                };
            }
        }
    }

    FormattedMessageParts {
        prose_text: format_inline_markdown(raw),
        has_code_block: false,
        code_lang: String::new(),
        code_body: String::new(),
    }
}

/// Convierte listas, citas y marcas Markdown en texto legible limpio para widgets de texto plano,
/// preservando enlaces e indicadores de énfasis sin inyectar sintaxis cruda innecesaria.
pub fn format_inline_markdown(raw: &str) -> String {
    let mut out_lines = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_start();
        let cleaned = if let Some(rest) = trimmed.strip_prefix("> ") {
            format!("│ {rest}")
        } else if let Some(rest) = trimmed.strip_prefix("- ") {
            format!("• {rest}")
        } else if let Some(rest) = trimmed.strip_prefix("* ") {
            format!("• {rest}")
        } else {
            line.to_string()
        };
        out_lines.push(strip_emphasis_markers(&cleaned));
    }
    if out_lines.is_empty() {
        strip_emphasis_markers(raw)
    } else {
        out_lines.join("\n")
    }
}

fn strip_emphasis_markers(input: &str) -> String {
    let mut s = input.to_string();
    // Evita alterar URLs o identificadores si no hay pares cerrados
    for marker in ["**", "__", "~~"] {
        while let Some(start) = s.find(marker) {
            let after = &s[start + marker.len()..];
            if let Some(end_rel) = after.find(marker)
                && end_rel > 0
            {
                let inner = after[..end_rel].to_string();
                let tail = after[end_rel + marker.len()..].to_string();
                let head = s[..start].to_string();
                s = format!("{head}{inner}{tail}");
            } else {
                break;
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_code_block_and_prose() {
        let raw =
            "Revisa **esta función**:\n```rust\nfn hola() { println!(\"LanEco\"); }\n```\nListo.";
        let parsed = parse_markdown_message(raw);
        assert!(parsed.has_code_block);
        assert_eq!(parsed.code_lang, "rust");
        assert_eq!(parsed.code_body, "fn hola() { println!(\"LanEco\"); }");
        assert_eq!(parsed.prose_text, "Revisa esta función:\nListo.");
    }

    #[test]
    fn formats_quotes_and_bullets() {
        let raw = "> Nota importante\n- Punto uno\n- Punto dos";
        let parsed = parse_markdown_message(raw);
        assert!(!parsed.has_code_block);
        assert_eq!(
            parsed.prose_text,
            "│ Nota importante\n• Punto uno\n• Punto dos"
        );
    }
}
