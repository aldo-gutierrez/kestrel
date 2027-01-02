use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone)]
struct InlineSpan {
    start: usize,
    end: usize,
    name: String,
}

struct MacroSpan {
    start: usize,
    end: usize,
    name: String,
    replacement: String,
}

pub(super) fn unused_inline_helpers(source: &str) -> String {
    let inline_spans = find_inline_spans(source);
    if inline_spans.is_empty() {
        return source.to_owned();
    }
    let macro_spans = find_macro_spans(source);
    let mut functions_by_name: HashMap<&str, Vec<&InlineSpan>> = HashMap::new();
    for span in &inline_spans {
        functions_by_name.entry(&span.name).or_default().push(span);
    }
    let mut macros_by_name: HashMap<&str, Vec<&MacroSpan>> = HashMap::new();
    for span in &macro_spans {
        macros_by_name.entry(&span.name).or_default().push(span);
    }

    let mut root = source.as_bytes().to_vec();
    for span in &inline_spans {
        root[span.start..span.end].fill(b' ');
    }
    for span in &macro_spans {
        root[span.start..span.end].fill(b' ');
    }

    let mut reachable_functions = HashSet::new();
    let mut reachable_macros = HashSet::new();
    let mut pending = identifiers(&root).collect::<VecDeque<_>>();
    while let Some(identifier) = pending.pop_front() {
        if let Some(spans) = functions_by_name.get(identifier.as_str()) {
            if reachable_functions.insert(identifier.clone()) {
                for span in spans {
                    pending.extend(identifiers(&source.as_bytes()[span.start..span.end]));
                }
            }
        }
        if let Some(spans) = macros_by_name.get(identifier.as_str()) {
            if reachable_macros.insert(identifier.clone()) {
                for span in spans {
                    pending.extend(identifiers(span.replacement.as_bytes()));
                }
            }
        }
    }

    let mut removed = inline_spans
        .iter()
        .filter(|span| !reachable_functions.contains(&span.name))
        .map(|span| (span.start, span.end))
        .chain(
            macro_spans
                .iter()
                .filter(|span| !reachable_macros.contains(&span.name))
                .map(|span| (span.start, span.end)),
        )
        .collect::<Vec<_>>();
    removed.sort_unstable_by_key(|span| span.0);

    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for (start, end) in removed {
        output.push_str(&source[cursor..start]);
        cursor = end;
    }
    output.push_str(&source[cursor..]);
    output
}

fn find_inline_spans(source: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let bytes = source.as_bytes();
    let mut line_start = 0;
    while line_start < bytes.len() {
        let line_end = bytes[line_start..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |offset| line_start + offset);
        let line = &source[line_start..line_end];
        let Some(inline_offset) = line.find("static inline") else {
            line_start = line_end.saturating_add(1);
            continue;
        };
        let prefix = &line[..inline_offset];
        let allowed_prefix = prefix.trim().is_empty() || prefix.trim().starts_with("KBC_TARGET_");
        if !allowed_prefix {
            line_start = line_end.saturating_add(1);
            continue;
        }

        let declaration_start = line_start + inline_offset;
        let Some(open_paren) = source[declaration_start..]
            .find('(')
            .map(|i| i + declaration_start)
        else {
            line_start = line_end.saturating_add(1);
            continue;
        };
        let Some(name) = last_identifier(&source[declaration_start..open_paren]) else {
            line_start = line_end.saturating_add(1);
            continue;
        };
        let Some((delimiter, delimiter_offset)) = find_declaration_delimiter(source, open_paren)
        else {
            line_start = line_end.saturating_add(1);
            continue;
        };
        let end = if delimiter == b'{' {
            let Some(close_brace) = matching_brace(source.as_bytes(), delimiter_offset) else {
                line_start = line_end.saturating_add(1);
                continue;
            };
            line_after(source, close_brace + 1)
        } else {
            line_after(source, delimiter_offset + 1)
        };
        spans.push(InlineSpan {
            start: line_start,
            end,
            name,
        });
        line_start = end;
    }
    spans
}

fn find_macro_spans(source: &str) -> Vec<MacroSpan> {
    let mut spans = Vec::new();
    let mut start = 0;
    while start < source.len() {
        let end = line_after(source, start);
        let line = source[start..end].trim_end_matches('\n');
        let directive = line.trim_start();
        if !directive.starts_with("#define") {
            start = end;
            continue;
        }

        let mut directive_end = end;
        let mut combined = line.to_owned();
        while combined.trim_end().ends_with('\\') && directive_end < source.len() {
            let next_end = line_after(source, directive_end);
            combined.push_str(source[directive_end..next_end].trim_end_matches('\n'));
            directive_end = next_end;
        }
        let text = combined.trim_start().strip_prefix("#define").unwrap_or("");
        let text = text.trim_start();
        let name_end = text
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count();
        if name_end != 0 {
            let name = text[..name_end].to_owned();
            let mut replacement_start = name_end;
            if text.as_bytes().get(replacement_start) == Some(&b'(') {
                let mut depth = 0usize;
                for (index, byte) in text.as_bytes()[replacement_start..].iter().enumerate() {
                    match byte {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                replacement_start += index + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            spans.push(MacroSpan {
                start,
                end: directive_end,
                name,
                replacement: text[replacement_start..].to_owned(),
            });
        }
        start = directive_end;
    }
    spans
}

fn find_declaration_delimiter(source: &str, start: usize) -> Option<(u8, usize)> {
    let bytes = source.as_bytes();
    let mut parentheses = 0usize;
    let mut index = start;
    while index < bytes.len() {
        match bytes[index] {
            b'(' => parentheses += 1,
            b')' => parentheses = parentheses.saturating_sub(1),
            b'{' if parentheses == 0 => return Some((b'{', index)),
            b';' if parentheses == 0 => return Some((b';', index)),
            _ => {}
        }
        index += 1;
    }
    None
}

fn matching_brace(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut index = open;
    let mut state = 0u8;
    while index < bytes.len() {
        let byte = bytes[index];
        let next = bytes.get(index + 1).copied();
        match state {
            1 if byte == b'\\' => index += 1,
            1 if byte == b'"' => state = 0,
            2 if byte == b'\\' => index += 1,
            2 if byte == b'\'' => state = 0,
            3 if byte == b'\n' => state = 0,
            4 if byte == b'*' && next == Some(b'/') => {
                state = 0;
                index += 1;
            }
            1..=4 => {}
            _ if byte == b'"' => state = 1,
            _ if byte == b'\'' => state = 2,
            _ if byte == b'/' && next == Some(b'/') => {
                state = 3;
                index += 1;
            }
            _ if byte == b'/' && next == Some(b'*') => {
                state = 4;
                index += 1;
            }
            _ if byte == b'{' => depth += 1,
            _ if byte == b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn last_identifier(prefix: &str) -> Option<String> {
    let bytes = prefix.as_bytes();
    let mut end = bytes.len();
    while end > 0 && !is_identifier_byte(bytes[end - 1]) {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && is_identifier_byte(bytes[start - 1]) {
        start -= 1;
    }
    (start < end).then(|| prefix[start..end].to_owned())
}

fn identifiers(bytes: &[u8]) -> impl Iterator<Item = String> + '_ {
    let mut index = 0;
    std::iter::from_fn(move || {
        while index < bytes.len() && !is_identifier_byte(bytes[index]) {
            index += 1;
        }
        if index == bytes.len() {
            return None;
        }
        let start = index;
        while index < bytes.len() && is_identifier_byte(bytes[index]) {
            index += 1;
        }
        Some(String::from_utf8_lossy(&bytes[start..index]).into_owned())
    })
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn line_after(source: &str, offset: usize) -> usize {
    source[offset..]
        .find('\n')
        .map_or(source.len(), |relative| offset + relative + 1)
}

#[cfg(test)]
mod tests {
    use super::unused_inline_helpers;

    #[test]
    fn keeps_reachable_inline_and_macro_dependencies() {
        let source = "\
#define USED_HELPER(x) needed_helper(x)
#define UNUSED_HELPER(x) (x)
static inline int needed_helper(int value) { return value + 1; }
static inline int unused_helper(int value) { return value - 1; }
int main(void) { return USED_HELPER(needed_helper(1)); }
";

        let pruned = unused_inline_helpers(source);

        assert!(pruned.contains("#define USED_HELPER"));
        assert!(pruned.contains("needed_helper"));
        assert!(pruned.contains("int main(void)"));
        assert!(!pruned.contains("#define UNUSED_HELPER"));
        assert!(!pruned.contains("unused_helper"));
    }
}
