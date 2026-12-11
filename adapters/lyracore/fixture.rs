use std::io::Write;
use std::process::{Command, Stdio};

use anyhow::{ensure, Context, Result};
use wire_client::cli::Invocation;
use wire_client::runner::{FixtureAdapter, PartyMember, PreparedClient};
use wire_client::scenario::{EventState, FixtureVerb};

pub struct Adapter {
    invocation: Invocation,
    endpoint: String,
    token: String,
    shard: String,
    /// Game Events the fixtures hold, to hand back to their calendar.
    events: Vec<u32>,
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
            events: Vec::new(),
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
            FixtureVerb::GameEvent { event, state } => {
                let reducer = match state {
                    EventState::Start => "debug_event_start",
                    EventState::Stop => "debug_event_stop",
                };
                vec![(reducer, json!([event]))]
            }
            FixtureVerb::Item { entry, count, .. } => {
                vec![("debug_grant_item", json!([guid, entry, count]))]
            }
            FixtureVerb::Spell { spell_id } => vec![("debug_learn_spell", json!([guid, spell_id]))],
            FixtureVerb::Quest { entry, .. } => vec![("debug_grant_quest", json!([guid, entry]))],
            FixtureVerb::Money { copper } => vec![("debug_set_money", json!([guid, copper]))],
            // The Characters' own requests form the party; see `form_party`.
            FixtureVerb::Party { .. } => Vec::new(),
            // Core makes the pet in one transaction, as vmangos' instant tame does. This needs a
            // core revision with the reducer.
            FixtureVerb::Pet { entry } => vec![("debug_grant_pet", json!([guid, entry]))],
            FixtureVerb::KnownFlightNode { node_id } => {
                vec![("debug_learn_taxi_node", json!([guid, node_id]))]
            }
            FixtureVerb::Creature { entry, offset, .. } => {
                vec![("debug_spawn_at_feet", json!([guid, entry, offset]))]
            }
            // Core spawns, tags for the Character and kills in one transaction, so the creature
            // never acts. This needs a core revision with the reducer.
            FixtureVerb::CreatureCorpse { entry, offset, .. } => {
                vec![("debug_spawn_corpse_at_feet", json!([guid, entry, offset]))]
            }
            // `debug_spawn_gameobject` takes an absolute position, faces north and invents a
            // template when the entry has none. This needs a core revision with the reducer.
            FixtureVerb::Gameobject { entry, offset, .. } => {
                vec![(
                    "debug_spawn_gameobject_at_feet",
                    json!([guid, entry, offset]),
                )]
            }
        })
        .collect()
}

impl FixtureAdapter for Adapter {
    fn prepare(&mut self, fixtures: &[FixtureVerb]) -> Result<PreparedClient> {
        self.prepare_in_party(fixtures, &mut [])
    }

    fn prepare_in_party(
        &mut self,
        fixtures: &[FixtureVerb],
        members: &mut [PartyMember<'_>],
    ) -> Result<PreparedClient> {
        let fixture = fixtures.first().context("Character fixture is required")?;
        let FixtureVerb::Character { at, .. } = fixture else {
            anyhow::bail!("Character must be the first fixture")
        };
        let mut client = super::create(&self.invocation, fixture)?;
        let guid = client.self_guid;
        for verb in fixtures.iter().filter(|verb| {
            !matches!(
                verb,
                FixtureVerb::Creature { .. }
                    | FixtureVerb::CreatureCorpse { .. }
                    | FixtureVerb::Gameobject { .. }
            )
        }) {
            for (reducer, args) in reducer_calls(guid, std::slice::from_ref(verb)) {
                self.call(reducer, args)?;
            }
            if let FixtureVerb::GameEvent { event, .. } = verb {
                self.events.push(*event);
            }
            if let FixtureVerb::Party { .. } = verb {
                super::form_party(&mut client, members, verb)?;
            }
        }
        drop(client);
        let mut client = super::connect(&self.invocation)?;
        client.player_login(guid)?;
        let mut bindings = std::collections::BTreeMap::new();
        for verb in fixtures {
            let (FixtureVerb::Creature { id, entry, offset }
            | FixtureVerb::CreatureCorpse { id, entry, offset }
            | FixtureVerb::Gameobject { id, entry, offset }) = verb
            else {
                continue;
            };
            let before = client.seen_guids.clone();
            for (reducer, args) in reducer_calls(guid, std::slice::from_ref(verb)) {
                self.call(reducer, args)?;
            }
            let spawned = if matches!(verb, FixtureVerb::Gameobject { .. }) {
                super::new_gameobject(&mut client, &before, *entry, &at.offset(*offset))?
            } else {
                super::new_creature(&mut client, &before, *entry, &at.offset(*offset))?
            };
            bindings.insert(id.clone(), spawned);
        }
        drop(client);
        let mut prepared = super::reconnect_checked(&self.invocation, fixture)?;
        super::verify_quest_fixtures(&mut prepared, fixtures)?;
        bindings.extend(super::verify_item_fixtures(&mut prepared, fixtures)?);
        super::verify_spell_fixtures(&mut prepared, fixtures)?;
        super::verify_corpse_fixtures(&mut prepared, fixtures, &bindings)?;
        super::verify_gameobject_fixtures(&mut prepared, fixtures, &bindings)?;
        super::verify_pet_fixture(&mut prepared, fixtures)?;
        prepared.fixtures = bindings;
        Ok(prepared)
    }

    fn reconnect(&mut self, fixture: &FixtureVerb) -> Result<PreparedClient> {
        super::reconnect_existing(&self.invocation, fixture)
    }

    fn cleanup(&mut self) -> Result<()> {
        while let Some(event) = self.events.pop() {
            self.call("debug_event_clear", serde_json::json!([event]))?;
        }
        Ok(())
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        if let Err(error) = self.cleanup() {
            eprintln!("LyraCore fixture cleanup failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gameobject_fixture_spawns_at_the_characters_offset() {
        let fixtures = [FixtureVerb::Gameobject {
            id: "gate".into(),
            entry: 175611,
            offset: 2.0,
        }];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![(
                "debug_spawn_gameobject_at_feet",
                serde_json::json!([17, 175611, 2.0])
            )]
        );
    }

    #[test]
    fn corpse_fixture_spawns_a_tagged_corpse_in_one_reducer_call() {
        let fixtures = [FixtureVerb::CreatureCorpse {
            id: "corpse".into(),
            entry: 3569,
            offset: 2.0,
        }];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![(
                "debug_spawn_corpse_at_feet",
                serde_json::json!([17, 3569, 2.0])
            )]
        );
    }

    #[test]
    fn party_fixture_calls_no_reducer() {
        let party = FixtureVerb::Party {
            members: vec!["member".into()],
            loot_method: Some(3),
            loot_threshold: Some(1),
        };
        assert_eq!(reducer_calls(17, &[party]), vec![]);
    }

    #[test]
    fn pet_fixture_grants_a_hunter_pet_of_the_entry() {
        assert_eq!(
            reducer_calls(17, &[FixtureVerb::Pet { entry: 299 }]),
            vec![("debug_grant_pet", serde_json::json!([17, 299]))]
        );
    }

    #[test]
    fn game_event_fixtures_hold_the_event_through_the_debug_reducers() {
        let fixtures = [
            FixtureVerb::GameEvent {
                event: 10,
                state: EventState::Start,
            },
            FixtureVerb::GameEvent {
                event: 12,
                state: EventState::Stop,
            },
        ];
        assert_eq!(
            reducer_calls(17, &fixtures),
            vec![
                ("debug_event_start", serde_json::json!([10])),
                ("debug_event_stop", serde_json::json!([12])),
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
