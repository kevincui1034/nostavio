//! Round 5 storage (`migrations/0009_round5.sql`): past applications, the import rule set, what
//! Claude may do, fact cards, chats and their items. Plain reads and writes; the behaviour is
//! the host's (areas C and D).

use nv_core::merge::name_key;
use nv_core::{AgentPerms, Chat, ChatItem, FactCard, PastApplication, RuleSet, Timestamp};

use crate::util::{ms, not_found, to_json};
use crate::{Durability, Result, Store};

impl Store {
    // ------------------------------------------------------------ history

    /// Every past application, newest import first (then by id).
    pub fn history(&self) -> Result<Vec<PastApplication>> {
        self.docs("SELECT json FROM history ORDER BY added_ms DESC, id", [])
    }

    /// Past applications at one company (by `merge::name_key`), newest import first.
    pub fn history_at(&self, company: &str) -> Result<Vec<PastApplication>> {
        self.docs(
            "SELECT json FROM history WHERE company_key = ?1 ORDER BY added_ms DESC, id",
            [name_key(company)],
        )
    }

    /// Insert or replace one row by `id`.
    pub fn upsert_history(&self, row: &PastApplication) -> Result<()> {
        self.exec(
            "INSERT INTO history (id, company_key, added_ms, json) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET company_key = excluded.company_key,
                 added_ms = excluded.added_ms, json = excluded.json",
            (
                &row.id,
                name_key(&row.company),
                ms(row.added),
                to_json(row)?,
            ),
        )?;
        Ok(())
    }

    /// Insert or replace several rows in one transaction.
    pub fn add_history(&self, rows: &[PastApplication]) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            for r in rows {
                s.upsert_history(r)?;
            }
            Ok(())
        })
    }

    /// Remove one row. `NotFound` when there is none.
    pub fn remove_history(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM history WHERE id = ?1", [id])? == 0 {
            return Err(not_found("history", id));
        }
        Ok(())
    }

    // ------------------------------------------------------------ the import rule set

    /// The user's differences from the built-in rules; none (the default) when never saved.
    pub fn rule_set(&self) -> Result<RuleSet> {
        Ok(self
            .doc("SELECT json FROM rule_set WHERE id = 1", [])?
            .unwrap_or_default())
    }

    pub fn set_rule_set(&self, set: &RuleSet, now: Timestamp) -> Result<()> {
        self.exec(
            "INSERT INTO rule_set (id, json, updated_ms) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json, updated_ms = excluded.updated_ms",
            (to_json(set)?, ms(now)),
        )?;
        Ok(())
    }

    // ------------------------------------------------------------ what Claude may do

    /// The stored permissions (normalised: the built-in always-denied list); the default
    /// (`Usual`, the shipped commands) when never saved.
    pub fn agent_perms(&self) -> Result<AgentPerms> {
        Ok(self
            .doc::<AgentPerms, _>("SELECT json FROM agent_perms WHERE id = 1", [])?
            .unwrap_or_default()
            .normalized())
    }

    /// Store `perms` (normalised first: a client's `always_denied` is never kept).
    pub fn set_agent_perms(&self, perms: &AgentPerms, now: Timestamp) -> Result<()> {
        let perms = perms.clone().normalized();
        self.exec(
            "INSERT INTO agent_perms (id, json, updated_ms) VALUES (1, ?1, ?2)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json, updated_ms = excluded.updated_ms",
            (to_json(&perms)?, ms(now)),
        )?;
        Ok(())
    }

    // ------------------------------------------------------------ fact cards

    pub fn fact_card(&self, note_id: &str) -> Result<Option<FactCard>> {
        self.doc("SELECT json FROM fact_cards WHERE note_id = ?1", [note_id])
    }

    pub fn set_fact_card(&self, note_id: &str, card: &FactCard, now: Timestamp) -> Result<()> {
        self.exec(
            "INSERT INTO fact_cards (note_id, updated_ms, json) VALUES (?1, ?2, ?3)
             ON CONFLICT (note_id) DO UPDATE SET updated_ms = excluded.updated_ms, json = excluded.json",
            (note_id, ms(now), to_json(card)?),
        )?;
        Ok(())
    }

    pub fn remove_fact_card(&self, note_id: &str) -> Result<()> {
        self.exec("DELETE FROM fact_cards WHERE note_id = ?1", [note_id])?;
        Ok(())
    }

    // ------------------------------------------------------------ chats

    /// Every chat, most recently updated first.
    pub fn chats(&self) -> Result<Vec<Chat>> {
        self.docs("SELECT json FROM chats ORDER BY updated_ms DESC, id", [])
    }

    pub fn chat(&self, id: &str) -> Result<Option<Chat>> {
        self.doc("SELECT json FROM chats WHERE id = ?1", [id])
    }

    /// Insert or replace a chat by `id` (its `agent` column mirrors `Chat::agent`, schema 10).
    pub fn upsert_chat(&self, chat: &Chat) -> Result<()> {
        self.exec(
            "INSERT INTO chats (id, updated_ms, json, agent) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET updated_ms = excluded.updated_ms, json = excluded.json,
                 agent = excluded.agent",
            (
                &chat.id,
                ms(chat.updated),
                to_json(chat)?,
                chat.agent.as_str(),
            ),
        )?;
        Ok(())
    }

    /// Remove a chat and its items. `NotFound` when there is none.
    pub fn remove_chat(&self, id: &str) -> Result<()> {
        if self.exec("DELETE FROM chats WHERE id = ?1", [id])? == 0 {
            return Err(not_found("chat", id));
        }
        Ok(())
    }

    /// A chat's items in order.
    pub fn chat_items(&self, chat_id: &str) -> Result<Vec<ChatItem>> {
        self.docs(
            "SELECT json FROM chat_items WHERE chat_id = ?1 ORDER BY seq, id",
            [chat_id],
        )
    }

    /// Insert or replace items by (`chat_id`, `id`), in one transaction (a streamed item is
    /// written again as it grows). The chat must exist.
    pub fn upsert_chat_items(&self, items: &[ChatItem]) -> Result<()> {
        self.atomic(Durability::Normal, |s| {
            for i in items {
                s.exec(
                    "INSERT INTO chat_items (chat_id, id, seq, json) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (chat_id, id) DO UPDATE SET seq = excluded.seq, json = excluded.json",
                    (&i.chat_id, &i.id, i.seq, to_json(i)?),
                )?;
            }
            Ok(())
        })
    }

    /// The next `seq` for a chat's new item (0 for an empty chat).
    pub fn next_chat_seq(&self, chat_id: &str) -> Result<u32> {
        let n = self.int(
            "SELECT COALESCE(MAX(seq) + 1, 0) FROM chat_items WHERE chat_id = ?1",
            [chat_id],
        )?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    // ------------------------------------------------------------ usage per step

    /// Per usage-ledger step since `since`: (step, rows, tokens), by step name. For `ai_use.get`
    /// (today's count and tokens per use; area C names the steps it records).
    pub fn usage_by_step(&self, since: Timestamp) -> Result<Vec<(String, u32, u64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT step, COUNT(*), COALESCE(SUM(input + output + cache_read + cache_write), 0)
             FROM usage WHERE at_ms >= ?1 GROUP BY step ORDER BY step",
        )?;
        let rows = stmt.query_map([ms(since)], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (step, n, tokens) = row?;
            out.push((
                step,
                u32::try_from(n).unwrap_or(u32::MAX),
                u64::try_from(tokens).unwrap_or(0),
            ));
        }
        Ok(out)
    }

    /// Per usage-ledger step since `since`: (step, cached input tokens), by step name (round 5
    /// correction: `ai_use.get` shows the cached part of each use's tokens beside them).
    pub fn cached_by_step(&self, since: Timestamp) -> Result<Vec<(String, u64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT step, COALESCE(SUM(cache_read), 0)
             FROM usage WHERE at_ms >= ?1 GROUP BY step ORDER BY step",
        )?;
        let rows = stmt.query_map([ms(since)], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (step, cached) = row?;
            out.push((step, u64::try_from(cached).unwrap_or(0)));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nv_core::{
        AgentKind, ChatItemBody, ChatState, Outcome, PermPreset, PermissionDecision, ScanMode,
        ScanRules, StepUsage, TableEdits,
    };

    fn past(id: &str, company: &str, at: i64) -> PastApplication {
        PastApplication {
            id: id.into(),
            company: company.into(),
            role: "Platform Engineer".into(),
            date: Some("2026-04-02".into()),
            outcome: Some(Outcome::Rejected),
            status: "Rejected".into(),
            source_file: "tracker.csv".into(),
            added: Timestamp::from_unix(at),
            ..PastApplication::default()
        }
    }

    #[test]
    fn history_round_trips_newest_first_and_by_company() {
        let s = Store::open_in_memory().unwrap();
        assert!(s.history().unwrap().is_empty());
        let a = past("h-1", "Brindle Labs, Inc.", 100);
        let b = past("h-2", "Alder Works", 200);
        s.add_history(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(s.history().unwrap(), vec![b.clone(), a.clone()]);
        // The company key is merge-normalised: suffixes and punctuation do not matter.
        assert_eq!(s.history_at("brindle labs").unwrap(), vec![a.clone()]);
        let mut a2 = a.clone();
        a2.notes = "Second round".into();
        s.upsert_history(&a2).unwrap();
        assert_eq!(s.history().unwrap().len(), 2);
        s.remove_history("h-1").unwrap();
        assert_eq!(s.history().unwrap(), vec![b]);
        assert!(matches!(
            s.remove_history("h-1"),
            Err(crate::StoreError::NotFound { .. })
        ));
    }

    #[test]
    fn rule_set_defaults_then_round_trips() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.rule_set().unwrap(), RuleSet::default());
        let set = RuleSet {
            skill_words: TableEdits {
                add: vec!["Phlebotomy".into()],
                remove: vec!["Go".into()],
            },
            scan: Some(ScanRules {
                mode: ScanMode::PickedFolders,
                folders: vec!["D:\\work".into()],
                ..ScanRules::default()
            }),
            ..RuleSet::default()
        };
        s.set_rule_set(&set, Timestamp::from_unix(1)).unwrap();
        s.set_rule_set(&set, Timestamp::from_unix(2)).unwrap();
        assert_eq!(s.rule_set().unwrap(), set);
    }

    #[test]
    fn agent_perms_default_and_never_keep_a_clients_denied_list() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.agent_perms().unwrap(), AgentPerms::default());
        let sent = AgentPerms {
            preset: PermPreset::Ask,
            allowed_commands: vec!["make".into()],
            always_denied: vec![],
        };
        s.set_agent_perms(&sent, Timestamp::from_unix(5)).unwrap();
        let got = s.agent_perms().unwrap();
        assert_eq!(got.preset, PermPreset::Ask);
        assert_eq!(got.allowed_commands, ["make"]);
        assert_eq!(got.always_denied.len(), nv_core::ALWAYS_DENIED.len());
    }

    #[test]
    fn fact_cards_round_trip() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.fact_card("tidewatch").unwrap(), None);
        let card = FactCard {
            stack: vec!["Rust".into()],
            files: 120,
            commits: Some(345),
            your_share: Some(92),
            ..FactCard::default()
        };
        s.set_fact_card("tidewatch", &card, Timestamp::from_unix(1))
            .unwrap();
        assert_eq!(s.fact_card("tidewatch").unwrap(), Some(card));
        s.remove_fact_card("tidewatch").unwrap();
        assert_eq!(s.fact_card("tidewatch").unwrap(), None);
    }

    fn chat(id: &str, updated: i64) -> Chat {
        Chat {
            id: id.into(),
            title: "Explain this project to me".into(),
            cwd: "C:\\Users\\demo\\code\\tidewatch".into(),
            agent: AgentKind::Claude,
            model: "sonnet".into(),
            session_id: "00000000-0000-4000-8000-000000000001".into(),
            created: Timestamp::from_unix(updated),
            updated: Timestamp::from_unix(updated),
            state: ChatState::Idle,
            turns: 0,
        }
    }

    /// Schema 10: a chat stored before the addendum (no `agent` in its JSON, no column) reads
    /// as Claude Code; a new chat keeps its agent in both places.
    #[test]
    fn chats_carry_their_agent_and_old_rows_read_claude() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(crate::DB_FILE);
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        for (_, sql) in &crate::MIGRATIONS[..9] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 9).unwrap();
        conn.execute(
            "INSERT INTO chats (id, updated_ms, json) VALUES ('c-old', 1000, ?1)",
            [r#"{"id":"c-old","title":"Old","cwd":"C:\\x","model":"sonnet","sessionId":"s-1"}"#],
        )
        .unwrap();
        drop(conn);
        let s = Store::open(&path).unwrap();
        let old = s.chat("c-old").unwrap().unwrap();
        assert_eq!(old.agent, AgentKind::Claude);
        assert_eq!(old.session_id, "s-1");
        let column = |id: &str| -> String {
            s.conn
                .query_row("SELECT agent FROM chats WHERE id = ?1", [id], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(column("c-old"), "claude");
        let mut new = chat("c-new", 2_000);
        new.agent = AgentKind::Opencode;
        s.upsert_chat(&new).unwrap();
        assert_eq!(column("c-new"), "opencode");
        assert_eq!(s.chat("c-new").unwrap().unwrap().agent, AgentKind::Opencode);
        new.agent = AgentKind::Gemini;
        s.upsert_chat(&new).unwrap();
        assert_eq!(column("c-new"), "gemini");
    }

    fn item(chat: &str, id: &str, seq: u32, body: ChatItemBody) -> ChatItem {
        ChatItem {
            id: id.into(),
            chat_id: chat.into(),
            seq,
            turn: 1,
            at: Timestamp::from_unix(10),
            body,
        }
    }

    #[test]
    fn chats_and_items_round_trip_and_cascade() {
        let s = Store::open_in_memory().unwrap();
        s.upsert_chat(&chat("c-1", 100)).unwrap();
        s.upsert_chat(&chat("c-2", 200)).unwrap();
        assert_eq!(
            s.chats()
                .unwrap()
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            ["c-2", "c-1"]
        );
        assert_eq!(s.next_chat_seq("c-1").unwrap(), 0);
        let user = item("c-1", "i-0", 0, ChatItemBody::User { text: "Hi".into() });
        let mut reply = item(
            "c-1",
            "i-1",
            1,
            ChatItemBody::Assistant {
                text: "Hel".into(),
                done: false,
            },
        );
        s.upsert_chat_items(&[user.clone(), reply.clone()]).unwrap();
        // The streamed reply grows in place.
        reply.body = ChatItemBody::Assistant {
            text: "Hello.".into(),
            done: true,
        };
        s.upsert_chat_items(std::slice::from_ref(&reply)).unwrap();
        assert_eq!(s.chat_items("c-1").unwrap(), vec![user, reply]);
        assert_eq!(s.next_chat_seq("c-1").unwrap(), 2);
        let card = item(
            "c-2",
            "i-0",
            0,
            ChatItemBody::Permission {
                request_id: "p-1".into(),
                tool: "Bash".into(),
                summary: "Run the tests".into(),
                detail: "npm test".into(),
                prefix: Some("npm test".into()),
                decision: Some(PermissionDecision::Deny),
            },
        );
        s.upsert_chat_items(std::slice::from_ref(&card)).unwrap();
        // An item needs its chat.
        assert!(
            s.upsert_chat_items(&[item("nope", "i-0", 0, ChatItemBody::default())])
                .is_err()
        );
        s.remove_chat("c-1").unwrap();
        assert!(
            s.chat_items("c-1").unwrap().is_empty(),
            "items go with the chat"
        );
        assert_eq!(s.chat_items("c-2").unwrap(), vec![card]);
        assert_eq!(s.chat("c-1").unwrap(), None);
        assert!(s.remove_chat("c-1").is_err());
    }

    #[test]
    fn usage_by_step_counts_rows_and_tokens_since() {
        let s = Store::open_in_memory().unwrap();
        let u = |n: u64| StepUsage {
            input: n,
            output: n,
            ..StepUsage::default()
        };
        s.record_usage(None, "chat", Timestamp::from_unix(50), u(1), None)
            .unwrap();
        s.record_usage(None, "chat", Timestamp::from_unix(150), u(10), None)
            .unwrap();
        s.record_usage(None, "draft_bullets", Timestamp::from_unix(160), u(3), None)
            .unwrap();
        assert_eq!(
            s.usage_by_step(Timestamp::from_unix(100)).unwrap(),
            vec![("chat".into(), 1, 20), ("draft_bullets".into(), 1, 6)]
        );
        // Cached input is summed apart (it is already inside the tokens above).
        let cached = StepUsage {
            input: 100,
            cache_read: 4_800,
            output: 9,
            ..StepUsage::default()
        };
        s.record_usage(None, "chat.codex", Timestamp::from_unix(170), cached, None)
            .unwrap();
        assert_eq!(
            s.usage_by_step(Timestamp::from_unix(100)).unwrap()[1],
            ("chat.codex".into(), 1, 4_909)
        );
        assert_eq!(
            s.cached_by_step(Timestamp::from_unix(100)).unwrap(),
            vec![
                ("chat".into(), 0),
                ("chat.codex".into(), 4_800),
                ("draft_bullets".into(), 0)
            ]
        );
    }
}
