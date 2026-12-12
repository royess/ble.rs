// Decode one complete double-quoted literal. The shell retains ownership of
// expansions, history syntax, concatenated words and the filename lookup.
pub(crate) fn double_quoted_literal(word: &str) -> Option<String> {
    let inner = word.strip_prefix('"')?.strip_suffix('"')?;
    let mut chars = inner.chars();
    let mut value = String::with_capacity(inner.len());
    while let Some(c) = chars.next() {
        match c {
            '"' | '`' | '$' | '!' | '^' => return None,
            '\\' => match chars.next()? {
                c @ ('"' | '\\') => value.push(c),
                // Leave shell-specific expansion and line continuations to
                // the evaluator, including any installed variable loaders.
                _ => return None,
            },
            _ => value.push(c),
        }
    }
    Some(value)
}
