use anyhow::{Context, Result};

use crate::trace::{GoldenTrace, Trace};

pub struct Entry {
    pub id: &'static str,
    pub scenario: &'static str,
    pub trace: &'static str,
}

pub const ENTRIES: &[Entry] = &[
    Entry {
        id: "account_preferences",
        scenario: include_str!("../scenarios/account_preferences.toml"),
        trace: include_str!("../traces/account_preferences.json"),
    },
    Entry {
        id: "area_updates",
        scenario: include_str!("../scenarios/area_updates.toml"),
        trace: include_str!("../traces/area_updates.json"),
    },
    Entry {
        id: "bank_slot_purchase",
        scenario: include_str!("../scenarios/bank_slot_purchase.toml"),
        trace: include_str!("../traces/bank_slot_purchase.json"),
    },
    Entry {
        id: "bank_slot_purchase__observer",
        scenario: include_str!("../scenarios/generated/bank_slot_purchase__observer.toml"),
        trace: include_str!("../traces/bank_slot_purchase__observer.json"),
    },
    Entry {
        id: "bank_slot_purchase__spawn_beside_viewer",
        scenario: include_str!(
            "../scenarios/generated/bank_slot_purchase__spawn_beside_viewer.toml"
        ),
        trace: include_str!("../traces/bank_slot_purchase__spawn_beside_viewer.json"),
    },
    Entry {
        id: "cast_and_interrupt",
        scenario: include_str!("../scenarios/cast_and_interrupt.toml"),
        trace: include_str!("../traces/cast_and_interrupt.json"),
    },
    Entry {
        id: "character_management",
        scenario: include_str!("../scenarios/character_management.toml"),
        trace: include_str!("../traces/character_management.json"),
    },
    Entry {
        id: "connection_identity",
        scenario: include_str!("../scenarios/connection_identity.toml"),
        trace: include_str!("../traces/connection_identity.json"),
    },
    Entry {
        id: "corpse_loot",
        scenario: include_str!("../scenarios/corpse_loot.toml"),
        trace: include_str!("../traces/corpse_loot.json"),
    },
    Entry {
        id: "faction_debug_controls",
        scenario: include_str!("../scenarios/faction_debug_controls.toml"),
        trace: include_str!("../traces/faction_debug_controls.json"),
    },
    Entry {
        id: "faction_preferences",
        scenario: include_str!("../scenarios/faction_preferences.toml"),
        trace: include_str!("../traces/faction_preferences.json"),
    },
    Entry {
        id: "gameobject_interaction",
        scenario: include_str!("../scenarios/gameobject_interaction.toml"),
        trace: include_str!("../traces/gameobject_interaction.json"),
    },
    Entry {
        id: "gossip_conditions",
        scenario: include_str!("../scenarios/gossip_conditions.toml"),
        trace: include_str!("../traces/gossip_conditions.json"),
    },
    Entry {
        id: "gossip_menu",
        scenario: include_str!("../scenarios/gossip_menu.toml"),
        trace: include_str!("../traces/gossip_menu.json"),
    },
    Entry {
        id: "home_binding",
        scenario: include_str!("../scenarios/home_binding.toml"),
        trace: include_str!("../traces/home_binding.json"),
    },
    Entry {
        id: "legacy_macro_request",
        scenario: include_str!("../scenarios/legacy_macro_request.toml"),
        trace: include_str!("../traces/legacy_macro_request.json"),
    },
    Entry {
        id: "lfg_preferences",
        scenario: include_str!("../scenarios/lfg_preferences.toml"),
        trace: include_str!("../traces/lfg_preferences.json"),
    },
    Entry {
        id: "lottery_requests",
        scenario: include_str!("../scenarios/lottery_requests.toml"),
        trace: include_str!("../traces/lottery_requests.json"),
    },
    Entry {
        id: "minigame_requests",
        scenario: include_str!("../scenarios/minigame_requests.toml"),
        trace: include_str!("../traces/minigame_requests.json"),
    },
    Entry {
        id: "pet_debug_controls",
        scenario: include_str!("../scenarios/pet_debug_controls.toml"),
        trace: include_str!("../traces/pet_debug_controls.json"),
    },
    Entry {
        id: "quest_completion",
        scenario: include_str!("../scenarios/quest_completion.toml"),
        trace: include_str!("../traces/quest_completion.json"),
    },
    Entry {
        id: "quest_log",
        scenario: include_str!("../scenarios/quest_log.toml"),
        trace: include_str!("../traces/quest_log.json"),
    },
    Entry {
        id: "quest_offers",
        scenario: include_str!("../scenarios/quest_offers.toml"),
        trace: include_str!("../traces/quest_offers.json"),
    },
    Entry {
        id: "quest_reward",
        scenario: include_str!("../scenarios/quest_reward.toml"),
        trace: include_str!("../traces/quest_reward.json"),
    },
    Entry {
        id: "spell_cast_channel",
        scenario: include_str!("../scenarios/spell_cast_channel.toml"),
        trace: include_str!("../traces/spell_cast_channel.json"),
    },
    Entry {
        id: "spell_cast_kinds",
        scenario: include_str!("../scenarios/spell_cast_kinds.toml"),
        trace: include_str!("../traces/spell_cast_kinds.json"),
    },
    Entry {
        id: "spell_direct_damage_outcomes",
        scenario: include_str!("../scenarios/spell_direct_damage_outcomes.toml"),
        trace: include_str!("../traces/spell_direct_damage_outcomes.json"),
    },
    Entry {
        id: "talent_learning",
        scenario: include_str!("../scenarios/talent_learning.toml"),
        trace: include_str!("../traces/talent_learning.json"),
    },
    Entry {
        id: "taxi_single_hop",
        scenario: include_str!("../scenarios/taxi_single_hop.toml"),
        trace: include_str!("../traces/taxi_single_hop.json"),
    },
    Entry {
        id: "taxi_single_hop__late_observer",
        scenario: include_str!("../scenarios/generated/taxi_single_hop__late_observer.toml"),
        trace: include_str!("../traces/taxi_single_hop__late_observer.json"),
    },
    Entry {
        id: "taxi_single_hop__reconnect",
        scenario: include_str!("../scenarios/generated/taxi_single_hop__reconnect.toml"),
        trace: include_str!("../traces/taxi_single_hop__reconnect.json"),
    },
    Entry {
        id: "time_and_played",
        scenario: include_str!("../scenarios/time_and_played.toml"),
        trace: include_str!("../traces/time_and_played.json"),
    },
    Entry {
        id: "time_controls",
        scenario: include_str!("../scenarios/time_controls.toml"),
        trace: include_str!("../traces/time_controls.json"),
    },
    Entry {
        id: "trainer_offers",
        scenario: include_str!("../scenarios/trainer_offers.toml"),
        trace: include_str!("../traces/trainer_offers.json"),
    },
    Entry {
        id: "trainer_purchases",
        scenario: include_str!("../scenarios/trainer_purchases.toml"),
        trace: include_str!("../traces/trainer_purchases.json"),
    },
    Entry {
        id: "two_character_visibility",
        scenario: include_str!("../scenarios/two_character_visibility.toml"),
        trace: include_str!("../traces/two_character_visibility.json"),
    },
    Entry {
        id: "two_character_visibility__opposite_faction",
        scenario: include_str!(
            "../scenarios/generated/two_character_visibility__opposite_faction.toml"
        ),
        trace: include_str!("../traces/two_character_visibility__opposite_faction.json"),
    },
    Entry {
        id: "vendor_offers",
        scenario: include_str!("../scenarios/vendor_offers.toml"),
        trace: include_str!("../traces/vendor_offers.json"),
    },
    Entry {
        id: "vendor_transactions",
        scenario: include_str!("../scenarios/vendor_transactions.toml"),
        trace: include_str!("../traces/vendor_transactions.json"),
    },
    Entry {
        id: "white_melee_outcomes",
        scenario: include_str!("../scenarios/white_melee_outcomes.toml"),
        trace: include_str!("../traces/white_melee_outcomes.json"),
    },
    Entry {
        id: "world_entry",
        scenario: include_str!("../scenarios/world_entry.toml"),
        trace: include_str!("../traces/world_entry.json"),
    },
];

pub fn get(id: &str) -> Result<GoldenTrace> {
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.id == id)
        .context("unknown scenario id")?;
    GoldenTrace::new(entry.scenario, Trace::parse(entry.trace.as_bytes())?)
}
