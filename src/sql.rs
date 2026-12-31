//! Reconstruct a SQL preview from the two payloads emitted by MyBatis.
//! Nothing in this module connects to a database or executes the result.

const MISMATCH: &str = "占位符与参数数量不一致";

pub fn render(sql: &str, parameters: &str) -> Result<String, &'static str> {
    let mut remaining = (!parameters.is_empty()).then_some(parameters);
    let mut output = String::with_capacity(sql.len() + parameters.len());
    let mut statement_end = 0;
    let mut i = 0;
    while i < sql.len() {
        let (kind, end) = token(sql, i)?;
        if kind == Kind::Marker {
            let (literal, rest) = next_value(remaining.ok_or(MISMATCH)?)?;
            output.push_str(&literal);
            remaining = rest;
        } else {
            output.push_str(&sql[i..end]);
        }
        if !matches!(kind, Kind::Comment | Kind::Space) {
            statement_end = output.len();
        }
        i = end;
    }
    if remaining.is_some() {
        return Err(MISMATCH);
    }
    if statement_end == 0 {
        return Err("缺少 SQL 语句");
    }
    // Terminate the statement before any trailing line comment.
    if !output[..statement_end].ends_with(';') {
        output.insert(statement_end, ';');
    }
    Ok(output)
}

// MyBatis joins values with ", " but does not escape commas in the values.
// A completed type suffix or a bare null marks a possible separator. Inspect
// each comma-delimited fragment only once, including very long string values.
fn next_value(text: &str) -> Result<(String, Option<&str>), &'static str> {
    let mut start = 0;
    for fragment in text.split(',') {
        let end = start + fragment.len();
        let value = if &text[..end] == "null" {
            "NULL".to_owned()
        } else if let Some((prefix, ty)) = fragment
            .strip_suffix(')')
            .and_then(|s| s.rsplit_once('('))
            .filter(|(_, ty)| is_type(ty))
        {
            literal(&text[..start + prefix.len()], ty)?
        } else {
            start = end + 1;
            continue;
        };
        let rest = text[end..]
            .strip_prefix(',')
            .map(|s| s.strip_prefix(' ').unwrap_or(s));
        return Ok((value, rest));
    }
    Err("参数格式不完整")
}

fn is_type(ty: &str) -> bool {
    let name = ty.trim_end_matches("[]");
    !name.is_empty()
        && !name.as_bytes()[0].is_ascii_digit()
        && name.bytes().all(|b| word_byte(b) || b == b'.')
}

fn literal(value: &str, ty: &str) -> Result<String, &'static str> {
    let name = ty.rsplit_once('.').map_or(ty, |(_, simple)| simple);
    match name {
        "Byte" | "Short" | "Integer" | "Long" | "BigInteger" | "byte" | "short" | "int"
        | "long" => {
            if !digits(unsigned(value)) {
                return Err("整数参数格式异常");
            }
            Ok(value.to_owned())
        }
        "BigDecimal" | "Float" | "Double" | "float" | "double" => {
            if !decimal(value) {
                return Err("数字参数格式异常");
            }
            Ok(value.to_owned())
        }
        "Boolean" | "boolean" if value.eq_ignore_ascii_case("true") => Ok("TRUE".to_owned()),
        "Boolean" | "boolean" if value.eq_ignore_ascii_case("false") => Ok("FALSE".to_owned()),
        "Boolean" | "boolean" => Err("布尔参数格式异常"),
        _ if ["[]", "Stream", "Reader", "Blob", "Clob", "Array"]
            .iter()
            .any(|suffix| name.ends_with(suffix)) =>
        {
            Err("日志无法还原二进制、流或数组参数")
        }
        _ => Ok(format!("'{}'", value.replace('\'', "''"))),
    }
}

fn unsigned(value: &str) -> &str {
    value.strip_prefix(['+', '-']).unwrap_or(value)
}

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn decimal(value: &str) -> bool {
    let mut mantissa = unsigned(value);
    if let Some((base, exponent)) = mantissa.split_once(['e', 'E']) {
        if !digits(unsigned(exponent)) {
            return false;
        }
        mantissa = base;
    }
    if let Some((whole, fraction)) = mantissa.split_once('.') {
        (!whole.is_empty() || !fraction.is_empty())
            && (whole.is_empty() || digits(whole))
            && (fraction.is_empty() || digits(fraction))
    } else {
        digits(mantissa)
    }
}

#[derive(PartialEq, Eq)]
enum Kind {
    Space,
    Word,
    Quoted,
    Comment,
    Marker,
    Symbol,
}

fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || !b.is_ascii()
}

// Both passes use the same lexer. Non-ASCII byte runs stay together, and all
// delimiters are ASCII, so every returned offset is a UTF-8 boundary.
fn token(sql: &str, i: usize) -> Result<(Kind, usize), &'static str> {
    let bytes = sql.as_bytes();
    let ch = bytes[i];
    let mut end = i + 1;
    let after_word = i > 0 && word_byte(bytes[i - 1]);
    if ch.is_ascii_whitespace() {
        while end < bytes.len() && bytes[end].is_ascii_whitespace() {
            end += 1;
        }
        return Ok((Kind::Space, end));
    }
    if bytes[i..].starts_with(b"--")
        || (ch == b'#' && (end == bytes.len() || bytes[end].is_ascii_whitespace()))
    {
        while end < bytes.len() && !matches!(bytes[end], b'\n' | b'\r') {
            end += 1;
        }
        return Ok((Kind::Comment, end));
    }
    if bytes[i..].starts_with(b"/*") {
        let mut depth = 1usize;
        end += 1;
        while end < bytes.len() {
            if bytes[end..].starts_with(b"/*") {
                depth += 1;
                end += 2;
            } else if bytes[end..].starts_with(b"*/") {
                depth -= 1;
                end += 2;
                if depth == 0 {
                    return Ok((Kind::Comment, end));
                }
            } else {
                end += 1;
            }
        }
        return Err("SQL 注释未闭合");
    }
    if matches!(ch, b'\'' | b'"' | b'`') || (ch == b'[' && !after_word) {
        let close = if ch == b'[' { b']' } else { ch };
        while end < bytes.len() {
            let b = bytes[end];
            end += 1;
            if b == b'\\' && close != b']' {
                end += 1;
            } else if b == close {
                if bytes.get(end) != Some(&close) {
                    return Ok((Kind::Quoted, end));
                }
                end += 1;
            }
        }
        return Err("SQL 引号未闭合");
    }
    if ch == b'$' && !after_word && !bytes.get(end).is_some_and(u8::is_ascii_digit) {
        let mut tag_end = end;
        while tag_end < bytes.len()
            && (bytes[tag_end].is_ascii_alphanumeric() || bytes[tag_end] == b'_')
        {
            tag_end += 1;
        }
        if bytes.get(tag_end) == Some(&b'$') {
            let delimiter = &sql[i..=tag_end];
            let start = tag_end + 1;
            let length = sql[start..].find(delimiter).ok_or("SQL 美元引号未闭合")?;
            return Ok((Kind::Quoted, start + length + delimiter.len()));
        }
    }
    if word_byte(ch) {
        while end < bytes.len() && word_byte(bytes[end]) {
            end += 1;
        }
        return Ok((Kind::Word, end));
    }
    Ok((
        if ch == b'?' {
            Kind::Marker
        } else {
            Kind::Symbol
        },
        end,
    ))
}

/// Change whitespace only at top-level clause boundaries.
pub fn format(sql: &str) -> String {
    let mut output = String::with_capacity(sql.len());
    let mut gap = "";
    let mut depth = 0usize;
    let mut cases = 0usize;
    let mut between = false;
    let mut previous = String::new();
    let mut i = 0;
    while i < sql.len() {
        let Ok((kind, end)) = token(sql, i) else {
            return sql.to_owned();
        };
        let text = &sql[i..end];
        i = end;
        if kind == Kind::Space {
            gap = text;
            continue;
        }
        let mut newline = false;
        let mut indent = false;
        if depth == 0 && kind == Kind::Word {
            let word = text.to_ascii_uppercase();
            let last = previous.as_str();
            let following = || {
                sql[end..]
                    .trim_start()
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_uppercase()
            };
            match word.as_str() {
                "CASE" => cases += 1,
                "END" => cases = cases.saturating_sub(1),
                _ if cases > 0 => {}
                "BETWEEN" => between = true,
                "AND" if between => between = false,
                "AND" | "OR" => {
                    newline = true;
                    indent = true;
                }
                "WHERE" | "HAVING" | "LIMIT" | "OFFSET" | "UNION" | "INTERSECT" | "EXCEPT"
                | "RETURNING" | "SET" | "VALUES" => newline = true,
                "FROM" => newline = !matches!(last, "DELETE" | "DISTINCT"),
                "SELECT" => newline = last != "AS",
                "ORDER" | "GROUP" => newline = following() == "BY",
                "LEFT" | "RIGHT" | "INNER" | "FULL" | "CROSS" | "NATURAL" => {
                    newline = last != "NATURAL"
                        && matches!(
                            following().as_str(),
                            "JOIN" | "OUTER" | "LEFT" | "RIGHT" | "INNER" | "FULL"
                        );
                }
                "JOIN" => {
                    newline = !matches!(
                        last,
                        "LEFT" | "RIGHT" | "INNER" | "OUTER" | "FULL" | "CROSS" | "NATURAL"
                    );
                }
                _ => {}
            }
            previous = word;
        } else if kind != Kind::Comment {
            match text {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
            previous.clear();
        }
        if newline && !output.is_empty() && (!gap.is_empty() || output.ends_with(')')) {
            output.push('\n');
            if indent {
                output.push_str("    ");
            }
        } else {
            output.push_str(gap);
        }
        output.push_str(text);
        gap = "";
    }
    output.push_str(gap);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_boolean_and_null() {
        assert_eq!(
            render(
                "SELECT ?, ?, ?, ?, ?, ?, ?, ?, ?",
                "null, null(String), (String), true(Boolean), FALSE(boolean), -2(Integer), 3.20(BigDecimal), -1.5E+12(Double), 33(java.lang.Long)"
            ).unwrap(),
            "SELECT NULL, 'null', '', TRUE, FALSE, -2, 3.20, -1.5E+12, 33;"
        );
        assert_eq!(render("SELECT 1", "").unwrap(), "SELECT 1;");
    }

    #[test]
    fn strings_dates_and_unicode() {
        assert_eq!(
            render(
                "SELECT ?, ?, ?",
                "  hello! (String),  O'Neil, Jr.(String), 中'文😄(String)"
            )
            .unwrap(),
            "SELECT '  hello! ', ' O''Neil, Jr.', '中''文😄';"
        );
        assert_eq!(
            render(
                "SELECT ?, ?",
                "2026-01-02T13:30(LocalDateTime), 2026-01-02 11:24:55.123(Timestamp)"
            )
            .unwrap(),
            "SELECT '2026-01-02T13:30', '2026-01-02 11:24:55.123';"
        );
        assert_eq!(
            render("SELECT ?, ?", "a(1), b, null, c?, $1(String),2(Integer)").unwrap(),
            "SELECT 'a(1), b, null, c?, $1', 2;"
        );
        let long = "a,".repeat(20_000);
        assert_eq!(
            render("SELECT ?", &format!("{long}z(String)")).unwrap(),
            format!("SELECT '{long}z';")
        );
    }

    #[test]
    fn ignore_quoted_and_commented_question_marks() {
        let prefix =
            "SELECT '?', 'it''s ?', 'isn\\'t ?', \"x?\", `?`, [x]]?], $$?$$, $tag$?$tag$, ";
        assert_eq!(
            render(&format!("{prefix}ARRAY[?, ?]"), "1(int), 2(int)").unwrap(),
            format!("{prefix}ARRAY[1, 2];")
        );
        assert_eq!(
            render("SELECT /* ? /* ? */ ? */ ? -- ?", "12(Integer)").unwrap(),
            "SELECT /* ? /* ? */ ? */ 12; -- ?"
        );
        assert_eq!(
            render("SELECT -- ?\n? # ?", "A(String)").unwrap(),
            "SELECT -- ?\n'A'; # ?"
        );
        assert_eq!(
            render("SELECT 1; /* ? */", "").unwrap(),
            "SELECT 1; /* ? */"
        );
    }

    #[test]
    fn reject_incomplete_or_unrecoverable_records() {
        for bad in [
            "",
            "not typed",
            "abc(String), x(String)",
            "null, x(String)",
            "1(Integer), ",
            "[B@75390459(byte[])",
            "data(ByteArrayInputStream)",
            "1 OR 1=1(Integer)",
            "true OR 1=1(Boolean)",
            "NaN(Double)",
            "1e2e3(Double)",
            ".(Double)",
        ] {
            assert!(render("SELECT ?", bad).is_err(), "{bad}");
        }
        for bad in [
            "SELECT '?",
            "SELECT /* ?",
            "SELECT $tag$?",
            "-- only a comment",
        ] {
            assert!(render(bad, "").is_err());
        }
        assert!(render("SELECT 1", "1(Integer)").is_err());
    }

    #[test]
    fn format_select_preserving_literals_and_between() {
        let sql = "select 'from AND ?', count(*) FROM 用户 u LEFT OUTER JOIN t ON t.id=u.id where n BETWEEN 1 AND 3 and t.s='x'' or y' OR x IN (select y from z) GROUP BY u.id ORDER BY u.id LIMIT 5;";
        let expected = "select 'from AND ?', count(*)\nFROM 用户 u\nLEFT OUTER JOIN t ON t.id=u.id\nwhere n BETWEEN 1 AND 3\n    and t.s='x'' or y'\n    OR x IN (select y from z)\nGROUP BY u.id\nORDER BY u.id\nLIMIT 5;";
        assert_eq!(format(sql), expected);
        assert_eq!(format(expected), expected);
    }

    #[test]
    fn format_changes_only_clause_spacing() {
        assert_eq!(
            format("INSERT INTO t(a,b) VALUES (1,2);"),
            "INSERT INTO t(a,b)\nVALUES (1,2);"
        );
        assert_eq!(
            format("UPDATE t SET a = 1 WHERE b = 2;"),
            "UPDATE t\nSET a = 1\nWHERE b = 2;"
        );
        assert_eq!(
            format("DELETE FROM t WHERE a != 1; -- OR"),
            "DELETE FROM t\nWHERE a != 1; -- OR"
        );
        assert_eq!(
            format("SELECT \"ORDER BY\", /* FROM */ LEFT(a, 2) FROM t INNER JOIN b ON b.id=t.id;"),
            "SELECT \"ORDER BY\", /* FROM */ LEFT(a, 2)\nFROM t\nINNER JOIN b ON b.id=t.id;"
        );
    }
}
