use crate::sql::render;
use std::borrow::Cow;
use std::collections::VecDeque;

const MAX_LINE: usize = 64 * 1024;
const MAX_PENDING: usize = 32;
const MAX_GAP: u64 = 2048;

#[derive(Clone, Debug)]
pub struct Statement {
    pub sql: String,
    pub mapper: String,
    pub header: String,
}

struct Pending {
    header: String,
    depth: usize,
    template: Option<String>,
    count: usize,
    line: u64,
    created: std::time::Instant,
}

impl Pending {
    fn expired(&self, line: u64) -> bool {
        if self.created.elapsed().as_secs() >= 60 {
            return true;
        }
        line - self.line > MAX_GAP
    }
}

/// Use a separate parser for each run and output stream.
#[derive(Default)]
pub struct Parser {
    partial: String,
    overflow: bool,
    pending: VecDeque<Pending>,
    line: u64,
}

impl Parser {
    pub fn push(&mut self, text: &str) -> Vec<Result<Statement, &'static str>> {
        let mut results = Vec::new();
        for chunk in text.split_inclusive('\n') {
            let part = chunk.strip_suffix('\n').unwrap_or(chunk);
            if part.len() > MAX_LINE - self.partial.len() {
                // A discarded line might contain a new Preparing or Parameters marker.
                self.pending.clear();
                self.partial.clear();
                self.overflow = true;
            }
            if !self.overflow {
                self.partial.push_str(part);
            }
            if chunk.ends_with('\n') {
                self.line += 1;
                if !self.overflow {
                    let mut line = std::mem::take(&mut self.partial);
                    if let Some(result) = self.parse(line.trim_end_matches('\r')) {
                        results.push(result);
                    }
                    line.clear();
                    self.partial = line;
                }
                self.overflow = false;
            }
        }
        results
    }

    fn parse(&mut self, line: &str) -> Option<Result<Statement, &'static str>> {
        let line = strip_ansi(line);
        let line = line.trim_start();
        let (header, depth, body) = if line.starts_with("Preparing:")
            || line.starts_with("Parameters:")
            || line.starts_with("Executing:")
        {
            ("", 0, line)
        } else {
            let (head, body) = line.split_once("==>")?;
            let prefix = head.trim_end_matches('=');
            // Keep thread, logger and trace labels as well as the nested-query depth.
            (prefix.trim(), head.len() - prefix.len(), body.trim_start())
        };
        let prefix = without_time(header);
        if let Some(sql) = body.strip_prefix("Executing:") {
            return Some(statement(sql.trim(), "", header, depth));
        }
        while self.pending.front().is_some_and(|p| p.expired(self.line)) {
            self.pending.pop_front();
        }
        let pos = self
            .pending
            .iter()
            .position(|p| p.depth == depth && without_time(&p.header) == prefix);
        if let Some(sql) = body.strip_prefix("Preparing:") {
            if let Some(i) = pos {
                // Never guess which request owns a parameter list when prefixes collide.
                self.pending[i].template = None;
                self.pending[i].count += 1;
            } else {
                while self.pending.len() == MAX_PENDING
                    || (!self.pending.is_empty()
                        && self
                            .pending
                            .iter()
                            .map(|p| p.header.len() + p.template.as_ref().map_or(0, String::len))
                            .sum::<usize>()
                            + line.len()
                            > 192 * 1024)
                {
                    self.pending.pop_front();
                }
                self.pending.push_back(Pending {
                    header: header.to_owned(),
                    depth,
                    template: Some(sql.trim().to_owned()),
                    count: 1,
                    line: self.line,
                    created: std::time::Instant::now(),
                });
            }
            return None;
        }
        let params = body.strip_prefix("Parameters:")?.trim_end();
        let i = pos?;
        let pending = &mut self.pending[i];
        pending.count -= 1;
        let result = match pending.template.as_deref() {
            // MyBatis adds one space. Extra leading spaces belong to the first string.
            Some(sql) => statement(
                sql,
                params.strip_prefix(' ').unwrap_or(params),
                &pending.header,
                depth,
            ),
            None => Err("多条 SQL 的日志前缀相同，无法配对，请在日志格式中加入线程名"),
        };
        if pending.count == 0 {
            self.pending.remove(i);
        }
        Some(result)
    }
}

fn statement(
    sql: &str,
    params: &str,
    prefix: &str,
    depth: usize,
) -> Result<Statement, &'static str> {
    let sql = render(sql, params)?;
    let mapper = prefix
        .rsplit(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '_' | '$'))
        .find(|name| {
            name.rsplit_once('.').is_some_and(|(owner, method)| {
                !method.is_empty()
                    && ["Mapper", "Dao", "DAO", "Repository"]
                        .iter()
                        .any(|s| owner.ends_with(*s))
            })
        })
        .unwrap_or_default()
        .to_owned();
    let header = if prefix.is_empty() {
        String::new()
    } else {
        format!("{} {}==>", prefix, "=".repeat(depth))
    };
    Ok(Statement {
        sql,
        mapper,
        header,
    })
}

// Match Logback's optional date, hh:mm:ss, fractional seconds and zone.
fn without_time(prefix: &str) -> &str {
    let s = prefix.strip_prefix('[').unwrap_or(prefix);
    let b = s.as_bytes();
    let clock = if b.len() >= 11
        && matches!(b[4], b'-' | b'/')
        && b[7] == b[4]
        && matches!(b[10], b' ' | b'T')
    {
        &s[11..]
    } else if b.len() >= 6
        && matches!(b[2], b'-' | b'/')
        && b[5] == b' '
        && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit())
    {
        &s[6..]
    } else {
        s
    };
    let b = clock.as_bytes();
    if b.len() < 8
        || !b[..8].iter().enumerate().all(|(i, c)| {
            if i == 2 || i == 5 {
                *c == b':'
            } else {
                c.is_ascii_digit()
            }
        })
    {
        return prefix;
    }
    clock[8..]
        .trim_start_matches(|c: char| {
            c.is_ascii_digit() || matches!(c, '.' | ',' | '+' | '-' | ':' | 'Z' | ']')
        })
        .trim_start()
}

fn strip_ansi(line: &str) -> Cow<'_, str> {
    if !line.contains("\x1b[") {
        return Cow::Borrowed(line);
    }
    let mut clean = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((before, escape)) = rest.split_once("\x1b[") {
        clean.push_str(before);
        let Some(end) = escape.find(|c: char| ('@'..='~').contains(&c)) else {
            return Cow::Borrowed(line);
        };
        rest = &escape[end + 1..];
    }
    clean.push_str(rest);
    Cow::Owned(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_markers_unicode_and_colors() {
        let mut parser = Parser::default();
        let text = "\x1b[32m[10:02:11,123] DEBUG c.d.UserMapper.one - ==>  Preparing: SELECT ?\x1b[0m\r\n\
                    [10:02:11,254] DEBUG c.d.UserMapper.one - ==> Parameters:   中文(String)\r\n";
        let mut out = vec![];
        for c in text.chars() {
            out.extend(parser.push(&c.to_string()));
        }
        assert_eq!(out.len(), 1);
        let entry = out.pop().unwrap().unwrap();
        assert_eq!(entry.mapper, "c.d.UserMapper.one");
        assert_eq!(entry.sql, "SELECT '  中文';");
    }

    #[test]
    fn threads_and_nested_selects_are_independent() {
        let mut parser = Parser::default();
        let out = parser.push(
            "2026-12-30T12:34:56.129+08:00 DEBUG --- [t1] ==> Preparing: SELECT x FROM t WHERE y=?\n\
             2026-12-30 12:34:56.234 DEBUG --- [t2] ==> Preparing: SELECT ?\n\
             DEBUG --- [t1] ====> Preparing: SELECT 3\n\
             unrelated output\n\
             DEBUG --- [t2] ==> Parameters: 2(Integer)\n\
             DEBUG --- [t1] ====> Parameters: \n\
             DEBUG --- [t1] ==> Parameters: 1(Long)\n",
        );
        let sql: Vec<_> = out.into_iter().map(|s| s.unwrap().sql).collect();
        assert_eq!(
            sql,
            ["SELECT 2;", "SELECT 3;", "SELECT x FROM t WHERE y=1;"]
        );
    }

    #[test]
    fn standalone_and_plain_logs() {
        let mut parser = Parser::default();
        let out = parser
            .push("UserDao.get - ==> Executing: SELECT 1\nPreparing: SELECT '==>'\nParameters:\n");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].as_ref().unwrap().mapper, "UserDao.get");
        assert_eq!(out[1].as_ref().unwrap().sql, "SELECT '==>';")
    }

    #[test]
    fn no_guessing_or_reusing_parameters() {
        let mut parser = Parser::default();
        let out = parser.push(
            "Preparing: SELECT ?\nPreparing: SELECT ?\nParameters: 1(Long)\nParameters: 2(Long)\n",
        );
        assert!(out.iter().all(Result::is_err));
        assert!(parser.push("Preparing: SELECT ?\nParameters: 3(Long)\n")[0].is_ok());
        assert!(parser.push("Parameters: 4(Long)\n").is_empty());
    }

    #[test]
    fn rejects_stale_or_oversized_input_and_recovers() {
        let mut parser = Parser::default();
        parser.push("Preparing: SELECT ?\n");
        parser.push(&"\n".repeat(MAX_GAP as usize));
        assert!(parser.push("Parameters: 3(Long)\n").is_empty());
        parser.push("Preparing: SELECT ?\n");
        parser.push(&"a".repeat(MAX_LINE + 1));
        assert!(parser.push("\nParameters: 3(Long)\n").is_empty());
        assert!(parser.push("Preparing: SELECT ?\nParameters: 3(Long)\n")[0].is_ok());
    }
}
