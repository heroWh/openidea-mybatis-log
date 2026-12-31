use openidea_plugin::{Invocation, host};

const AMBIGUOUS: &str = "找到多处同名声明，无法唯一定位 Mapper";

pub fn jump(ctx: &Invocation, mapper: &str) -> Result<(), String> {
    let project = ctx.project().ok_or("请先打开项目")?;
    if mapper.len() > 512
        || mapper.split('.').any(|s| {
            s.is_empty()
                || !s
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
        })
    {
        return Err("日志中没有可定位的 Mapper 方法".into());
    }
    let (owner, method) = mapper.rsplit_once('.').ok_or("缺少 Mapper 方法名")?;
    let class = owner.rsplit('.').next().unwrap();
    let root = format!(
        "{}/",
        project.root()?.replace('\\', "/").trim_end_matches('/')
    );
    let mut budget = 4 * 1024 * 1024u64;
    for ext in ["xml", "java"] {
        let name = format!("{class}.{ext}");
        let paths = project.find_files(&format!("**/{name}"), 17)?;
        if paths.len() > 16 {
            return Err(AMBIGUOUS.into());
        }
        let mut hit = None;
        for absolute in paths {
            let path = absolute.replace('\\', "/");
            let Some(rel) = path.strip_prefix(&root) else {
                continue;
            };
            if rel.rsplit('/').next() != Some(name.as_str())
                || rel.contains(':')
                || rel
                    .split('/')
                    .any(|s| matches!(s, "" | "." | ".." | "target" | "build" | "out"))
            {
                continue;
            }
            budget = budget
                .checked_sub(project.stat(rel)?.size)
                .ok_or("Mapper 文件过大")?;
            let text = project.read_file(rel)?;
            let offsets = if ext == "xml" {
                xml_matches(&text, owner, method)
            } else {
                java_matches(&text, owner, class, method)
            };
            for offset in offsets {
                if hit.is_some() {
                    return Err(AMBIGUOUS.into());
                }
                let line = text[..offset].bytes().filter(|b| *b == b'\n').count() as u32;
                hit = Some((rel.to_string(), line));
            }
        }
        if let Some((path, line)) = hit {
            return Ok(host::open_location(&path, line, 0)?);
        }
    }
    Err(format!(
        "未在当前项目的同名 XML 或 Java 接口中找到 {mapper}"
    ))
}

// Logback can drop leading packages and abbreviate components to initials.
fn matches_owner(logged: &str, actual: &str) -> bool {
    let mut parts = actual.rsplit('.');
    logged.rsplit('.').enumerate().all(|(i, part)| {
        parts.next().is_some_and(|full| {
            full == part || (i > 0 && part.len() == 1 && full.starts_with(part))
        })
    })
}

fn attr<'a>(mut attrs: &'a str, key: &str) -> Option<&'a str> {
    while let Some((name, rest)) = attrs.split_once('=') {
        let value = rest.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, tail) = value[1..].split_once(quote)?;
        if name.trim() == key {
            return Some(value);
        }
        attrs = tail;
    }
    None
}

fn xml_matches(text: &str, owner: &str, method: &str) -> Vec<usize> {
    let mut hits = Vec::new();
    let mut active = false;
    let mut rest = text;
    while let Some((_, after)) = rest.split_once('<') {
        if after.starts_with("!--") || after.starts_with("![CDATA[") {
            let end = if after.starts_with("!--") {
                "-->"
            } else {
                "]]>"
            };
            rest = after.split_once(end).map_or("", |(_, tail)| tail);
            continue;
        }
        let Some((tag, tail)) = after.split_once('>') else {
            break;
        };
        rest = tail;
        let (kind, attrs) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        match kind {
            "mapper" => {
                active = attr(attrs, "namespace").is_some_and(|ns| matches_owner(owner, ns))
            }
            "/mapper" => active = false,
            "select" | "update" | "insert" | "delete"
                if active && attr(attrs, "id") == Some(method) =>
            {
                hits.push(text.len() - after.len() - 1);
                if hits.len() > 1 {
                    break;
                }
            }
            _ => {}
        }
    }
    hits
}

fn java_matches(text: &str, owner: &str, class: &str, method: &str) -> Vec<usize> {
    // Only look for declarations at the first level of the named interface.
    let mut rest = text;
    let mut package = "";
    let mut depth = 0usize;
    let mut active = false;
    let mut hits = Vec::new();
    while !rest.is_empty() {
        let prev = text.len() - rest.len();
        let ch = rest.chars().next().unwrap();
        rest = &rest[ch.len_utf8()..];
        match ch {
            '/' if rest.starts_with('/') => rest = rest.split_once('\n').map_or("", |(_, r)| r),
            '/' if rest.starts_with('*') => rest = rest.split_once("*/").map_or("", |(_, r)| r),
            '"' | '\'' => {
                let mut chars = rest.chars();
                while let Some(c) = chars.next() {
                    if c == ch {
                        break;
                    }
                    if c == '\\' {
                        chars.next();
                    }
                }
                rest = chars.as_str();
            }
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    active = false;
                }
            }
            _ if ch.is_alphanumeric() || matches!(ch, '_' | '$') => {
                let word = &text[prev..];
                rest = rest
                    .trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$'));
                let word = &word[..word.len() - rest.len()];
                if depth == 0 && word == "package" {
                    package = rest.split(';').next().unwrap().trim();
                } else if depth == 0 && word == "interface" {
                    active = rest
                        .trim_start()
                        .split([' ', '\n', '\r', '\t', '{', '<'])
                        .next()
                        == Some(class)
                        && matches_owner(owner, &format!("{package}.{class}"));
                } else if active
                    && depth == 1
                    && word == method
                    && rest.trim_start().starts_with('(')
                    && text[..prev].ends_with(char::is_whitespace)
                {
                    hits.push(prev);
                    if hits.len() > 1 {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn xml_wins_and_comments_do_not_match() {
        let host = MockHost::install();
        host.add_file(
            "src/UserMapper.java",
            "package com.demo; public interface UserMapper { int get(); }",
        );
        host.add_file(
            "res/UserMapper.xml",
            "<mapper namespace='com.demo.UserMapper'>\n\
            <!-- <select id='get'> -->\n<select\n id = \"get\">SELECT 1</select></mapper>",
        );
        jump(&host.invocation(), "c.d.UserMapper.get").unwrap();
        assert_eq!(
            host.opened_locations(),
            vec![("res/UserMapper.xml".into(), 2, 0)]
        );
    }

    #[test]
    fn java_fallback_rejects_other_packages_and_overloads() {
        let host = MockHost::install();
        host.add_file(
            "src/UserMapper.java",
            "package com.demo;\ninterface UserMapper {\n\
            // int get();\n @Select(\"select get()\")\n int get();\n int put(); int put(int id); }",
        );
        let ctx = host.invocation();
        assert!(jump(&ctx, "org.demo.UserMapper.get").is_err());
        assert!(jump(&ctx, "UserMapper.put").is_err());
        assert!(jump(&ctx, "../UserMapper.get").is_err());
        jump(&ctx, "UserMapper.get").unwrap();
        assert_eq!(
            host.opened_locations(),
            vec![("src/UserMapper.java".into(), 4, 0)]
        );
    }
}
