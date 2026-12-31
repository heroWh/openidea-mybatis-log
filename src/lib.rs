mod log;
mod nav;
mod sql;

use log::{Parser, Statement};
use openidea_plugin::views::{Body, View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    ConsoleLinkRule, Context, Error, Event, Invocation, Plugin, RunOutputEvent, host,
    register_plugin,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    time::{SystemTime, UNIX_EPOCH},
};

const VIEW: &str = "sql";
const ROW_LIMIT: usize = 300;
const BYTE_LIMIT: usize = 512 * 1024;
const IMPORT_LIMIT: usize = 256 * 1024;

#[derive(Serialize)]
struct Row {
    id: u64,
    time: u64,
    run: String,
    mapper: String,
    header: String,
    sql: String,
    pretty: String,
}
impl Row {
    fn bytes(&self) -> usize {
        self.sql.len() + self.pretty.len() + self.mapper.len() + self.header.len() + self.run.len()
    }
}

// Small LRU caches bound the amount of data kept by a long-running workbench.
fn recent<K: PartialEq, V: Default>(items: &mut VecDeque<(K, V)>, key: K, limit: usize) -> &mut V {
    let entry = items
        .iter()
        .position(|v| v.0 == key)
        .and_then(|i| items.remove(i))
        .unwrap_or_else(|| (key, V::default()));
    items.push_front(entry);
    items.truncate(limit);
    &mut items[0].1
}

#[derive(Default)]
struct Session {
    streams: VecDeque<((String, String), Parser)>,
    rows: VecDeque<Row>,
    bytes: usize,
    seq: u64,
    skipped: u64,
    paused: bool,
    channel: String,
    preference: String,
}

impl Session {
    fn set_paused(&mut self, paused: bool) -> Result<(), Error> {
        if paused != self.paused {
            // Only the project switch is persisted. Never store log contents.
            host::storage::set(&self.preference, if paused { "off" } else { "on" })?;
            self.paused = paused;
            self.streams.clear();
        }
        self.send(None, false)
    }

    fn push(
        &mut self,
        run: &str,
        records: Vec<Result<Statement, &'static str>>,
        output: &mut String,
    ) {
        for record in records {
            let Ok(Statement {
                sql,
                mapper,
                header,
            }) = record
            else {
                self.skipped += 1;
                continue;
            };
            self.seq += 1;
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let row = Row {
                id: self.seq,
                time,
                run: run.to_owned(),
                mapper,
                header,
                pretty: sql::format(&sql),
                sql,
            };
            if row.bytes() > BYTE_LIMIT {
                self.skipped += 1;
                continue;
            }
            let source = if row.header.is_empty() {
                &row.run
            } else {
                &row.header
            };
            output.push_str(&format!("-- {} -- {}\n{}\n\n", row.id, source, row.sql));
            self.bytes += row.bytes();
            self.rows.push_back(row);
            while self.rows.len() > ROW_LIMIT || self.bytes > BYTE_LIMIT {
                self.bytes -= self.rows.pop_front().unwrap().bytes();
            }
        }
    }

    fn send(&self, after: Option<u64>, imported: bool) -> Result<(), Error> {
        let start = self
            .rows
            .partition_point(|r| after.is_some_and(|i| r.id <= i));
        let rows: Vec<_> = self.rows.iter().skip(start).collect();
        let data = json!({"kind":"rows","imported":imported,"reset":after.is_none(),"rows":rows,"paused":self.paused,
            "first":self.rows.front().map(|r|r.id),"skipped":self.skipped});
        host::post_view_message(VIEW, &data.to_string())
    }

    fn import(&mut self, text: &str) -> Result<(), Error> {
        if text.len() > IMPORT_LIMIT {
            return Err("单次请选取 256 KiB 以内的日志".into());
        }
        let records = Parser::default().push(&format!("{text}\n"));
        if !records.iter().any(Result::is_ok) {
            return Err(records
                .into_iter()
                .find_map(Result::err)
                .unwrap_or("请提供完整的 Preparing 和 Parameters 日志")
                .into());
        }
        let mut output = String::new();
        self.push("手动导入", records, &mut output);
        host::output_append(&self.channel, &output)?;
        self.send(None, true)
    }

    fn action(&mut self, msg: Message, ctx: &Invocation) -> Result<(), Error> {
        match msg {
            Message::Ready => self.send(None, false),
            Message::Pause { value } => self.set_paused(value),
            Message::Clear => {
                self.rows.clear();
                self.bytes = 0;
                self.skipped = 0;
                self.streams.clear();
                host::output_clear(&self.channel)?;
                self.send(None, false)
            }
            Message::Output => host::output_reveal(&self.channel),
            Message::Import { text } => self.import(&text),
            Message::Jump { id } => {
                let row = self.rows.iter().find(|r| r.id == id).ok_or("记录已过期")?;
                nav::jump(ctx, &row.mapper)?;
                Ok(())
            }
            Message::Copy { ids, pretty } => {
                if ids.is_empty() || ids.len() > ROW_LIMIT {
                    return Err("请选择 SQL".into());
                }
                let mut text = String::new();
                for id in ids {
                    let row = self
                        .rows
                        .iter()
                        .find(|r| r.id == id)
                        .ok_or("记录已过期，请重新选择")?;
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(if pretty { &row.pretty } else { &row.sql });
                    if text.len() > BYTE_LIMIT {
                        return Err("复制内容过大".into());
                    }
                }
                host::copy_to_clipboard(&text)?;
                feedback("已复制 SQL", false)
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Message {
    Ready,
    Clear,
    Pause { value: bool },
    Output,
    Import { text: String },
    Jump { id: u64 },
    Copy { ids: Vec<u64>, pretty: bool },
}

fn feedback(text: &str, error: bool) -> Result<(), Error> {
    host::post_view_message(
        VIEW,
        &json!({"kind":"feedback","text":text,"error":error}).to_string(),
    )
}

#[derive(Default)]
struct MyBatis {
    projects: VecDeque<(String, Session)>,
}

impl MyBatis {
    fn session(&mut self, ctx: &Invocation) -> &mut Session {
        let root = ctx
            .project()
            .and_then(|p| p.root().ok())
            .unwrap_or_default();
        let s = recent(&mut self.projects, root.clone(), 6);
        if s.channel.is_empty() {
            let mut hash = DefaultHasher::new();
            root.hash(&mut hash);
            let name: String = root
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("")
                .chars()
                .filter(|ch| !ch.is_control())
                .take(18)
                .collect();
            s.preference = format!("enabled-{:016x}", hash.finish());
            s.paused = host::storage::get(&s.preference).ok().flatten().as_deref() != Some("on");
            s.channel = format!("MyBatis SQL · {name} {:08x}", hash.finish() as u32);
        }
        s
    }
}

impl Plugin for MyBatis {
    fn activate(&mut self, _: &Context) -> Result<(), Error> {
        // The manifest subscribes before the process starts, even when the view is closed.
        host::set_console_links(&[ConsoleLinkRule::new(r"==>\s+Parameters:", "show")
            .tooltip("启用并打开 MyBatis Log")
            .style("underline")])
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        let s = self.session(ctx);
        if s.paused {
            return;
        }
        let (seq, skipped) = (s.seq, s.skipped);
        let mut output = String::new();
        for event in events {
            let Event::Other { kind, data } = event else {
                continue;
            };
            if kind != "run-output" {
                continue;
            }
            let Ok(e) = serde_json::from_str::<RunOutputEvent>(data) else {
                continue;
            };
            if e.stream == "system" {
                continue;
            }
            let parser = recent(&mut s.streams, (e.run_id.clone(), e.stream), 8);
            let records = parser.push(&e.text);
            s.push(&e.run_id, records, &mut output);
        }
        if !output.is_empty() {
            let _ = host::output_append(&s.channel, &output);
        }
        if s.seq != seq || s.skipped != skipped {
            let _ = s.send(Some(seq), false);
        }
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "toggle" | "show" => {
                let s = self.session(ctx);
                let disable = id == "toggle" && !s.paused;
                s.set_paused(disable)?;
                if disable {
                    return Ok(Some("已停用 MyBatis SQL 日志".into()));
                }
                host::reveal_view(VIEW)?;
            }
            "output" => host::output_reveal(&self.session(ctx).channel)?,
            "selection" => {
                let editor = ctx.editor().ok_or("请先在编辑器中选中 MyBatis 日志")?;
                let doc = editor.document()?;
                let selected = editor
                    .selections()?
                    .into_iter()
                    .find_map(|r| doc.text_in(r).filter(|s| !s.is_empty()))
                    .ok_or("请先选中 Preparing 和 Parameters 日志")?;
                self.session(ctx).import(selected)?;
                host::reveal_view(VIEW)?;
            }
            _ => return Err(Error::NotFound(id.into())),
        }
        Ok(None)
    }
}

impl Views for MyBatis {
    fn render(&mut self, _: &str, _: Option<Viewport>, _: &Invocation) -> Result<View, Error> {
        Ok(View::new(Body::Message("MyBatis SQL".into())))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view == VIEW
            && let ViewEvent::Message(data) = event
        {
            let Ok(msg) = serde_json::from_str::<Message>(&data) else {
                return Ok(());
            };
            if let Err(err) = self.session(ctx).action(msg, ctx) {
                feedback(&err.to_string(), true)?;
            }
        }
        Ok(())
    }
}
register_plugin!(MyBatis, views);

#[cfg(test)]
mod tests;
