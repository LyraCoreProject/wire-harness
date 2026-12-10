use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{ensure, Context, Result};
use wire_client::cli::Invocation;
use wire_client::runner::{FixtureAdapter, PreparedClient};
use wire_client::scenario::FixtureVerb;

pub struct Adapter {
    invocation: Invocation,
    endpoint: String,
    token: String,
    shard: String,
}

impl Adapter {
    pub fn new(invocation: &Invocation) -> Result<Self> {
        let endpoint = std::env::var("WIRE_REALM_URL").context("WIRE_REALM_URL is required")?;
        let port = endpoint
            .strip_prefix("http://127.0.0.1:")
            .context("fixture endpoint must be http://127.0.0.1:PORT")?;
        ensure!(port.parse::<u16>()? != 0, "fixture port must be nonzero");
        let token = std::fs::read_to_string(
            std::env::var("WIRE_OPERATOR_TOKEN_FILE")
                .context("WIRE_OPERATOR_TOKEN_FILE is required")?,
        )?;
        let token = token.trim().to_owned();
        ensure!(
            !token.is_empty()
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
            "invalid Operator token file"
        );
        let shard = std::env::var("WIRE_SHARD").context("WIRE_SHARD is required")?;
        ensure!(
            !shard.is_empty()
                && shard
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "invalid Shard name"
        );
        Ok(Self {
            invocation: invocation.clone(),
            endpoint,
            token,
            shard,
        })
    }

    fn call(&self, reducer: &str, args: serde_json::Value) -> Result<()> {
        let mut child = Command::new("curl")
            .args([
                "--silent",
                "--show-error",
                "--fail",
                "--max-time",
                "10",
                "--config",
                "-",
                "--request",
                "POST",
            ])
            .arg(format!(
                "{}/v1/database/{}/call/{reducer}",
                self.endpoint, self.shard
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        let config = format!("header = \"Authorization: Bearer {}\"\nheader = \"Content-Type: application/json\"\ndata = {}\n", self.token, serde_json::to_string(&args.to_string())?);
        child
            .stdin
            .take()
            .context("curl stdin")?
            .write_all(config.as_bytes())?;
        let status = child.wait_with_output()?;
        ensure!(status.status.success(), "fixture reducer {reducer} failed");
        Ok(())
    }
}

fn reducer_calls(guid: u64, fixtures: &[FixtureVerb]) -> Vec<(&'static str, serde_json::Value)> {
    use serde_json::json;
    fixtures
        .iter()
        .flat_map(|fixture| match fixture {
            FixtureVerb::Character { level, at, .. } => vec![
                ("debug_set_level", json!([guid, level])),
                (
                    "debug_teleport",
                    json!([guid, at.map, at.x, at.y, at.z, at.orientation]),
                ),
            ],
            FixtureVerb::Item { entry, count, .. } => {
                vec![("debug_grant_item", json!([guid, entry, count]))]
            }
            FixtureVerb::Spell { spell_id } => vec![("debug_learn_spell", json!([guid, spell_id]))],
            FixtureVerb::Quest { entry, .. } => vec![("debug_grant_quest", json!([guid, entry]))],
            FixtureVerb::Money { copper } => vec![("debug_set_money", json!([guid, copper]))],
            FixtureVerb::KnownFlightNode { node_id } => {
                vec![("debug_learn_taxi_node", json!([guid, node_id]))]
            }
            FixtureVerb::Creature { entry, offset, .. }
            | FixtureVerb::CreatureCorpse { entry, offset, .. } => {
                vec![("debug_spawn_at_feet", json!([guid, entry, offset]))]
            }
        })
        .collect()
}

/// The Character's damage takes the Loot Tag; the kill then credits the Character, as a vmangos
/// GM kill keeps a Character's tag. The damage reducer leaves the creature at 1 health or more.
fn corpse_calls(character: u64, creature: u64) -> [(&'static str, serde_json::Value); 2] {
    use serde_json::json;
    [
        ("debug_apply_damage", json!([creature, u32::MAX, character])),
        ("debug_kill_creature", json!([character, creature])),
    ]
}

impl FixtureAdapter for Adapter {
    fn prepare(&mut self, fixtures: &[FixtureVerb]) -> Result<PreparedClient> {
        let fixture = fixtures.first().context("Character fixture is required")?;
        let FixtureVerb::Character { at, .. } = fixture else {
            anyhow::bail!("Character must be the first fixture")
        };
        let client = super::create(&self.invocation, fixture)?;
        let guid = client.self_guid;
        for verb in fixtures.iter().filter(|verb| {
            !matches!(
                verb,
                FixtureVerb::Creature { .. } | FixtureVerb::CreatureCorpse { .. }
            )
        }) {
            for (reducer, args) in reducer_calls(guid, std::slice::from_ref(verb)) {
                self.call(reducer, args)?;
            }
        }
        drop(client);
        let mut client = super::connect(&self.invocation)?;
        client.player_login(guid)?;
        let mut bindings = std::collections::BTreeMap::new();
        for verb in fixtures {
            let (FixtureVerb::Creature { id, entry, offset }
            | FixtureVerb::CreatureCorpse { id, entry, offset }) = verb
            else {
                continue;
            };
            let before = client.seen_guids.clone();
            for (reducer, args) in reducer_calls(guid, std::slice::from_ref(verb)) {
                self.call(reducer, args)?;
            }
            let creature = super::new_creature(&mut client, &before, *entry, &at.offset(*offset))?;
            if matches!(verb, FixtureVerb::CreatureCorpse { .. }) {
                for (reducer, args) in corpse_calls(guid, creature) {
                    self.call(reducer, args)?;
                }
            }
            bindings.insert(id.clone(), creature);
        }
        drop(client);
        let mut prepared = super::reconnect_checked(&self.invocation, fixture)?;
        super::verify_quest_fixtures(&mut prepared, fixtures)?;
        bindings.extend(super::verify_item_fixtures(&mut prepared, fixtures)?);
        super::verify_spell_fixtures(&mut prepared, fixtures)?;
        super::verify_corpse_fixtures(&mut prepared, fixtures, &bindings)?;
        prepared.fixtures = bindings;
        Ok(prepared)
    }

    fn reconnect(&mut self, fixture: &FixtureVerb) -> Result<PreparedClient> {
        super::reconnect_existing(&self.invocation, fixture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpse_fixture_spawns_then_is_tagged_and_killed_by_the_character() {
        let fixtures = [FixtureVerb::CreatureCorpse {
            id: "corpse".into(),
            entry: 3569,
            offset: 2.0,
        }];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![("debug_spawn_at_feet", serde_json::json!([17, 3569, 2.0]))]
        );
        assert_eq!(
            corpse_calls(17, 99),
            [
                ("debug_apply_damage", serde_json::json!([99, u32::MAX, 17])),
                ("debug_kill_creature", serde_json::json!([17, 99])),
            ]
        );
    }

    #[test]
    fn spell_fixture_uses_the_existing_learn_reducer() {
        assert_eq!(
            reducer_calls(17, &[FixtureVerb::Spell { spell_id: 5504 }]),
            vec![("debug_learn_spell", serde_json::json!([17, 5504]))]
        );
    }

    #[test]
    fn complete_quest_uses_the_same_normal_grant_path() {
        let fixtures = [FixtureVerb::Quest {
            entry: 2158,
            state: wire_client::scenario::QuestState::Complete,
        }];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![("debug_grant_quest", serde_json::json!([17, 2158]))]
        );
    }

    #[test]
    fn item_fixture_passes_entry_and_count_to_the_grant_reducer() {
        let fixtures = [FixtureVerb::Item {
            id: "linen".into(),
            entry: 2589,
            count: 2,
        }];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![("debug_grant_item", serde_json::json!([17, 2589, 2]))]
        );
    }

    #[test]
    fn incomplete_quest_uses_the_grant_reducer() {
        let fixtures = [FixtureVerb::Quest {
            entry: 7,
            state: wire_client::scenario::QuestState::Incomplete,
        }];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![("debug_grant_quest", serde_json::json!([17, 7]))]
        );
    }

    #[test]
    fn taxi_fixtures_call_the_agreed_debug_reducers() {
        let fixtures = vec![
            FixtureVerb::Money { copper: 1000 },
            FixtureVerb::KnownFlightNode { node_id: 2 },
            FixtureVerb::KnownFlightNode { node_id: 4 },
            FixtureVerb::Creature {
                id: "master".into(),
                entry: 352,
                offset: 2.0,
            },
        ];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![
                ("debug_set_money", serde_json::json!([17, 1000])),
                ("debug_learn_taxi_node", serde_json::json!([17, 2])),
                ("debug_learn_taxi_node", serde_json::json!([17, 4])),
                ("debug_spawn_at_feet", serde_json::json!([17, 352, 2.0])),
            ]
        );
    }
}
