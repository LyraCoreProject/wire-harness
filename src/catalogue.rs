use anyhow::{Context, Result};

use crate::trace::{GoldenTrace, Trace};

pub struct Entry {
    pub id: &'static str,
    pub scenario: &'static str,
    pub trace: &'static str,
}

pub const ENTRIES: &[Entry] = &[
    Entry {
        id: "account_controls",
        scenario: include_str!("../scenarios/account_controls.toml"),
        trace: include_str!("../traces/account_controls.json"),
    },
    Entry {
        id: "account_preferences",
        scenario: include_str!("../scenarios/account_preferences.toml"),
        trace: include_str!("../traces/account_preferences.json"),
    },
    Entry {
        id: "action_buttons",
        scenario: include_str!("../scenarios/action_buttons.toml"),
        trace: include_str!("../traces/action_buttons.json"),
    },
    Entry {
        id: "active_mover",
        scenario: include_str!("../scenarios/active_mover.toml"),
        trace: include_str!("../traces/active_mover.json"),
    },
    Entry {
        id: "ammunition",
        scenario: include_str!("../scenarios/ammunition.toml"),
        trace: include_str!("../traces/ammunition.json"),
    },
    Entry {
        id: "area_discovery",
        scenario: include_str!("../scenarios/area_discovery.toml"),
        trace: include_str!("../traces/area_discovery.json"),
    },
    Entry {
        id: "area_updates",
        scenario: include_str!("../scenarios/area_updates.toml"),
        trace: include_str!("../traces/area_updates.json"),
    },
    Entry {
        id: "auction_house",
        scenario: include_str!("../scenarios/auction_house.toml"),
        trace: include_str!("../traces/auction_house.json"),
    },
    Entry {
        id: "backstab_slice_and_dice",
        scenario: include_str!("../scenarios/backstab_slice_and_dice.toml"),
        trace: include_str!("../traces/backstab_slice_and_dice.json"),
    },
    Entry {
        id: "bag_management",
        scenario: include_str!("../scenarios/bag_management.toml"),
        trace: include_str!("../traces/bag_management.json"),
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
        id: "battleground_entry",
        scenario: include_str!("../scenarios/battleground_entry.toml"),
        trace: include_str!("../traces/battleground_entry.json"),
    },
    Entry {
        id: "battleground_queue",
        scenario: include_str!("../scenarios/battleground_queue.toml"),
        trace: include_str!("../traces/battleground_queue.json"),
    },
    Entry {
        id: "battleground_state",
        scenario: include_str!("../scenarios/battleground_state.toml"),
        trace: include_str!("../traces/battleground_state.json"),
    },
    Entry {
        id: "block_both_strikes",
        scenario: include_str!("../scenarios/block_both_strikes.toml"),
        trace: include_str!("../traces/block_both_strikes.json"),
    },
    Entry {
        id: "bug_reports",
        scenario: include_str!("../scenarios/bug_reports.toml"),
        trace: include_str!("../traces/bug_reports.json"),
    },
    Entry {
        id: "cast_and_interrupt",
        scenario: include_str!("../scenarios/cast_and_interrupt.toml"),
        trace: include_str!("../traces/cast_and_interrupt.json"),
    },
    Entry {
        id: "channel_membership",
        scenario: include_str!("../scenarios/channel_membership.toml"),
        trace: include_str!("../traces/channel_membership.json"),
    },
    Entry {
        id: "channel_settings",
        scenario: include_str!("../scenarios/channel_settings.toml"),
        trace: include_str!("../traces/channel_settings.json"),
    },
    Entry {
        id: "character_management",
        scenario: include_str!("../scenarios/character_management.toml"),
        trace: include_str!("../traces/character_management.json"),
    },
    Entry {
        id: "character_movement",
        scenario: include_str!("../scenarios/character_movement.toml"),
        trace: include_str!("../traces/character_movement.json"),
    },
    Entry {
        id: "character_presence",
        scenario: include_str!("../scenarios/character_presence.toml"),
        trace: include_str!("../traces/character_presence.json"),
    },
    Entry {
        id: "character_progression",
        scenario: include_str!("../scenarios/character_progression.toml"),
        trace: include_str!("../traces/character_progression.json"),
    },
    Entry {
        id: "charm",
        scenario: include_str!("../scenarios/charm.toml"),
        trace: include_str!("../traces/charm.json"),
    },
    Entry {
        id: "chat_emotes",
        scenario: include_str!("../scenarios/chat_emotes.toml"),
        trace: include_str!("../traces/chat_emotes.json"),
    },
    Entry {
        id: "chat_messages",
        scenario: include_str!("../scenarios/chat_messages.toml"),
        trace: include_str!("../traces/chat_messages.json"),
    },
    Entry {
        id: "cheetah_impact",
        scenario: include_str!("../scenarios/cheetah_impact.toml"),
        trace: include_str!("../traces/cheetah_impact.json"),
    },
    Entry {
        id: "cheetah_magic",
        scenario: include_str!("../scenarios/cheetah_magic.toml"),
        trace: include_str!("../traces/cheetah_magic.json"),
    },
    Entry {
        id: "cinematics",
        scenario: include_str!("../scenarios/cinematics.toml"),
        trace: include_str!("../traces/cinematics.json"),
    },
    Entry {
        id: "client_telemetry",
        scenario: include_str!("../scenarios/client_telemetry.toml"),
        trace: include_str!("../traces/client_telemetry.json"),
    },
    Entry {
        id: "combo_target_switch",
        scenario: include_str!("../scenarios/combo_target_switch.toml"),
        trace: include_str!("../traces/combo_target_switch.json"),
    },
    Entry {
        id: "connection_identity",
        scenario: include_str!("../scenarios/connection_identity.toml"),
        trace: include_str!("../traces/connection_identity.json"),
    },
    Entry {
        id: "corpse_controls",
        scenario: include_str!("../scenarios/corpse_controls.toml"),
        trace: include_str!("../traces/corpse_controls.json"),
    },
    Entry {
        id: "corpse_loot",
        scenario: include_str!("../scenarios/corpse_loot.toml"),
        trace: include_str!("../traces/corpse_loot.json"),
    },
    Entry {
        id: "creature_controls",
        scenario: include_str!("../scenarios/creature_controls.toml"),
        trace: include_str!("../traces/creature_controls.json"),
    },
    Entry {
        id: "creature_script_behavior",
        scenario: include_str!("../scenarios/creature_script_behavior.toml"),
        trace: include_str!("../traces/creature_script_behavior.json"),
    },
    Entry {
        id: "creature_world_behavior",
        scenario: include_str!("../scenarios/creature_world_behavior.toml"),
        trace: include_str!("../traces/creature_world_behavior.json"),
    },
    Entry {
        id: "death_and_resurrection",
        scenario: include_str!("../scenarios/death_and_resurrection.toml"),
        trace: include_str!("../traces/death_and_resurrection.json"),
    },
    Entry {
        id: "debug_motion_controls",
        scenario: include_str!("../scenarios/debug_motion_controls.toml"),
        trace: include_str!("../traces/debug_motion_controls.json"),
    },
    Entry {
        id: "direct_trade",
        scenario: include_str!("../scenarios/direct_trade.toml"),
        trace: include_str!("../traces/direct_trade.json"),
    },
    Entry {
        id: "divine_shield_immunity",
        scenario: include_str!("../scenarios/divine_shield_immunity.toml"),
        trace: include_str!("../traces/divine_shield_immunity.json"),
    },
    Entry {
        id: "dodge_both_strikes",
        scenario: include_str!("../scenarios/dodge_both_strikes.toml"),
        trace: include_str!("../traces/dodge_both_strikes.json"),
    },
    Entry {
        id: "duel_periodic_break",
        scenario: include_str!("../scenarios/duel_periodic_break.toml"),
        trace: include_str!("../traces/duel_periodic_break.json"),
    },
    Entry {
        id: "duel_response",
        scenario: include_str!("../scenarios/duel_response.toml"),
        trace: include_str!("../traces/duel_response.json"),
    },
    Entry {
        id: "energy_recovery",
        scenario: include_str!("../scenarios/energy_recovery.toml"),
        trace: include_str!("../traces/energy_recovery.json"),
    },
    Entry {
        id: "environmental_timers",
        scenario: include_str!("../scenarios/environmental_timers.toml"),
        trace: include_str!("../traces/environmental_timers.json"),
    },
    Entry {
        id: "equipment_accessories",
        scenario: include_str!("../scenarios/equipment_accessories.toml"),
        trace: include_str!("../traces/equipment_accessories.json"),
    },
    Entry {
        id: "equipment_armor",
        scenario: include_str!("../scenarios/equipment_armor.toml"),
        trace: include_str!("../traces/equipment_armor.json"),
    },
    Entry {
        id: "equipment_display",
        scenario: include_str!("../scenarios/equipment_display.toml"),
        trace: include_str!("../traces/equipment_display.json"),
    },
    Entry {
        id: "equipment_hands",
        scenario: include_str!("../scenarios/equipment_hands.toml"),
        trace: include_str!("../traces/equipment_hands.json"),
    },
    Entry {
        id: "equipment_ranged",
        scenario: include_str!("../scenarios/equipment_ranged.toml"),
        trace: include_str!("../traces/equipment_ranged.json"),
    },
    Entry {
        id: "equipment_two_hand",
        scenario: include_str!("../scenarios/equipment_two_hand.toml"),
        trace: include_str!("../traces/equipment_two_hand.json"),
    },
    Entry {
        id: "evade_return",
        scenario: include_str!("../scenarios/evade_return.toml"),
        trace: include_str!("../traces/evade_return.json"),
    },
    Entry {
        id: "eventai_aggro_talk",
        scenario: include_str!("../scenarios/eventai_aggro_talk.toml"),
        trace: include_str!("../traces/eventai_aggro_talk.json"),
    },
    Entry {
        id: "eventai_allistarj_net",
        scenario: include_str!("../scenarios/eventai_allistarj_net.toml"),
        trace: include_str!("../traces/eventai_allistarj_net.json"),
    },
    Entry {
        id: "eventai_bowman",
        scenario: include_str!("../scenarios/eventai_bowman.toml"),
        trace: include_str!("../traces/eventai_bowman.json"),
    },
    Entry {
        id: "eventai_death_pyron",
        scenario: include_str!("../scenarios/eventai_death_pyron.toml"),
        trace: include_str!("../traces/eventai_death_pyron.json"),
    },
    Entry {
        id: "eventai_distance_condition",
        scenario: include_str!("../scenarios/eventai_distance_condition.toml"),
        trace: include_str!("../traces/eventai_distance_condition.json"),
    },
    Entry {
        id: "eventai_emote_taruc",
        scenario: include_str!("../scenarios/eventai_emote_taruc.toml"),
        trace: include_str!("../traces/eventai_emote_taruc.json"),
    },
    Entry {
        id: "eventai_flee_zalazane",
        scenario: include_str!("../scenarios/eventai_flee_zalazane.toml"),
        trace: include_str!("../traces/eventai_flee_zalazane.json"),
    },
    Entry {
        id: "eventai_hit_gelk",
        scenario: include_str!("../scenarios/eventai_hit_gelk.toml"),
        trace: include_str!("../traces/eventai_hit_gelk.json"),
    },
    Entry {
        id: "eventai_hp_rejuvenation",
        scenario: include_str!("../scenarios/eventai_hp_rejuvenation.toml"),
        trace: include_str!("../traces/eventai_hp_rejuvenation.json"),
    },
    Entry {
        id: "eventai_jarad_salute",
        scenario: include_str!("../scenarios/eventai_jarad_salute.toml"),
        trace: include_str!("../traces/eventai_jarad_salute.json"),
    },
    Entry {
        id: "eventai_keever",
        scenario: include_str!("../scenarios/eventai_keever.toml"),
        trace: include_str!("../traces/eventai_keever.json"),
    },
    Entry {
        id: "eventai_los_dreamscythe",
        scenario: include_str!("../scenarios/eventai_los_dreamscythe.toml"),
        trace: include_str!("../traces/eventai_los_dreamscythe.json"),
    },
    Entry {
        id: "eventai_mekkatorque_sound",
        scenario: include_str!("../scenarios/eventai_mekkatorque_sound.toml"),
        trace: include_str!("../traces/eventai_mekkatorque_sound.json"),
    },
    Entry {
        id: "eventai_nearby_object",
        scenario: include_str!("../scenarios/eventai_nearby_object.toml"),
        trace: include_str!("../traces/eventai_nearby_object.json"),
    },
    Entry {
        id: "eventai_nullifier",
        scenario: include_str!("../scenarios/eventai_nullifier.toml"),
        trace: include_str!("../traces/eventai_nullifier.json"),
    },
    Entry {
        id: "eventai_ooc_talk",
        scenario: include_str!("../scenarios/eventai_ooc_talk.toml"),
        trace: include_str!("../traces/eventai_ooc_talk.json"),
    },
    Entry {
        id: "eventai_phase_lasher",
        scenario: include_str!("../scenarios/eventai_phase_lasher.toml"),
        trace: include_str!("../traces/eventai_phase_lasher.json"),
    },
    Entry {
        id: "eventai_player_condition",
        scenario: include_str!("../scenarios/eventai_player_condition.toml"),
        trace: include_str!("../traces/eventai_player_condition.json"),
    },
    Entry {
        id: "eventai_range_corruption",
        scenario: include_str!("../scenarios/eventai_range_corruption.toml"),
        trace: include_str!("../traces/eventai_range_corruption.json"),
    },
    Entry {
        id: "eventai_reflection",
        scenario: include_str!("../scenarios/eventai_reflection.toml"),
        trace: include_str!("../traces/eventai_reflection.json"),
    },
    Entry {
        id: "eventai_rend_winter_veil",
        scenario: include_str!("../scenarios/eventai_rend_winter_veil.toml"),
        trace: include_str!("../traces/eventai_rend_winter_veil.json"),
    },
    Entry {
        id: "eventai_root_dispel",
        scenario: include_str!("../scenarios/eventai_root_dispel.toml"),
        trace: include_str!("../traces/eventai_root_dispel.json"),
    },
    Entry {
        id: "eventai_sethir",
        scenario: include_str!("../scenarios/eventai_sethir.toml"),
        trace: include_str!("../traces/eventai_sethir.json"),
    },
    Entry {
        id: "eventai_soul_drain",
        scenario: include_str!("../scenarios/eventai_soul_drain.toml"),
        trace: include_str!("../traces/eventai_soul_drain.json"),
    },
    Entry {
        id: "eventai_spawn_condition",
        scenario: include_str!("../scenarios/eventai_spawn_condition.toml"),
        trace: include_str!("../traces/eventai_spawn_condition.json"),
    },
    Entry {
        id: "eventai_spawn_dorius",
        scenario: include_str!("../scenarios/eventai_spawn_dorius.toml"),
        trace: include_str!("../traces/eventai_spawn_dorius.json"),
    },
    Entry {
        id: "eventai_spawn_zumrah",
        scenario: include_str!("../scenarios/eventai_spawn_zumrah.toml"),
        trace: include_str!("../traces/eventai_spawn_zumrah.json"),
    },
    Entry {
        id: "eventai_timer_cat",
        scenario: include_str!("../scenarios/eventai_timer_cat.toml"),
        trace: include_str!("../traces/eventai_timer_cat.json"),
    },
    Entry {
        id: "eventai_totem_evade",
        scenario: include_str!("../scenarios/eventai_totem_evade.toml"),
        trace: include_str!("../traces/eventai_totem_evade.json"),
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
        id: "failed_transfer",
        scenario: include_str!("../scenarios/failed_transfer.toml"),
        trace: include_str!("../traces/failed_transfer.json"),
    },
    Entry {
        id: "friends_and_ignores",
        scenario: include_str!("../scenarios/friends_and_ignores.toml"),
        trace: include_str!("../traces/friends_and_ignores.json"),
    },
    Entry {
        id: "frost_nova_shared_cooldown",
        scenario: include_str!("../scenarios/frost_nova_shared_cooldown.toml"),
        trace: include_str!("../traces/frost_nova_shared_cooldown.json"),
    },
    Entry {
        id: "game_event_39_start",
        scenario: include_str!("../scenarios/game_event_39_start.toml"),
        trace: include_str!("../traces/game_event_39_start.json"),
    },
    Entry {
        id: "game_event_39_stop",
        scenario: include_str!("../scenarios/game_event_39_stop.toml"),
        trace: include_str!("../traces/game_event_39_stop.json"),
    },
    Entry {
        id: "game_event_8_start",
        scenario: include_str!("../scenarios/game_event_8_start.toml"),
        trace: include_str!("../traces/game_event_8_start.json"),
    },
    Entry {
        id: "game_event_8_stop",
        scenario: include_str!("../scenarios/game_event_8_stop.toml"),
        trace: include_str!("../traces/game_event_8_stop.json"),
    },
    Entry {
        id: "game_event_ai_39_start",
        scenario: include_str!("../scenarios/game_event_ai_39_start.toml"),
        trace: include_str!("../traces/game_event_ai_39_start.json"),
    },
    Entry {
        id: "game_event_ai_39_stop",
        scenario: include_str!("../scenarios/game_event_ai_39_stop.toml"),
        trace: include_str!("../traces/game_event_ai_39_stop.json"),
    },
    Entry {
        id: "game_event_amorous_8_start",
        scenario: include_str!("../scenarios/game_event_amorous_8_start.toml"),
        trace: include_str!("../traces/game_event_amorous_8_start.json"),
    },
    Entry {
        id: "game_event_amorous_8_stop",
        scenario: include_str!("../scenarios/game_event_amorous_8_stop.toml"),
        trace: include_str!("../traces/game_event_amorous_8_stop.json"),
    },
    Entry {
        id: "game_event_calendar_envoys",
        scenario: include_str!("../scenarios/game_event_calendar_envoys.toml"),
        trace: include_str!("../traces/game_event_calendar_envoys.json"),
    },
    Entry {
        id: "game_event_darkmoon_elwynn",
        scenario: include_str!("../scenarios/game_event_darkmoon_elwynn.toml"),
        trace: include_str!("../traces/game_event_darkmoon_elwynn.json"),
    },
    Entry {
        id: "game_event_gandling_2_start",
        scenario: include_str!("../scenarios/game_event_gandling_2_start.toml"),
        trace: include_str!("../traces/game_event_gandling_2_start.json"),
    },
    Entry {
        id: "game_event_gandling_2_stop",
        scenario: include_str!("../scenarios/game_event_gandling_2_stop.toml"),
        trace: include_str!("../traces/game_event_gandling_2_stop.json"),
    },
    Entry {
        id: "game_event_guard_34_start",
        scenario: include_str!("../scenarios/game_event_guard_34_start.toml"),
        trace: include_str!("../traces/game_event_guard_34_start.json"),
    },
    Entry {
        id: "game_event_guard_34_stop",
        scenario: include_str!("../scenarios/game_event_guard_34_stop.toml"),
        trace: include_str!("../traces/game_event_guard_34_stop.json"),
    },
    Entry {
        id: "game_event_status_27_start",
        scenario: include_str!("../scenarios/game_event_status_27_start.toml"),
        trace: include_str!("../traces/game_event_status_27_start.json"),
    },
    Entry {
        id: "game_event_status_27_stop",
        scenario: include_str!("../scenarios/game_event_status_27_stop.toml"),
        trace: include_str!("../traces/game_event_status_27_stop.json"),
    },
    Entry {
        id: "game_event_status_8_start",
        scenario: include_str!("../scenarios/game_event_status_8_start.toml"),
        trace: include_str!("../traces/game_event_status_8_start.json"),
    },
    Entry {
        id: "game_event_status_8_stop",
        scenario: include_str!("../scenarios/game_event_status_8_stop.toml"),
        trace: include_str!("../traces/game_event_status_8_stop.json"),
    },
    Entry {
        id: "game_event_switch_27_start",
        scenario: include_str!("../scenarios/game_event_switch_27_start.toml"),
        trace: include_str!("../traces/game_event_switch_27_start.json"),
    },
    Entry {
        id: "game_event_switch_27_stop",
        scenario: include_str!("../scenarios/game_event_switch_27_stop.toml"),
        trace: include_str!("../traces/game_event_switch_27_stop.json"),
    },
    Entry {
        id: "game_events",
        scenario: include_str!("../scenarios/game_events.toml"),
        trace: include_str!("../traces/game_events.json"),
    },
    Entry {
        id: "gameobject_chair",
        scenario: include_str!("../scenarios/gameobject_chair.toml"),
        trace: include_str!("../traces/gameobject_chair.json"),
    },
    Entry {
        id: "gameobject_chest",
        scenario: include_str!("../scenarios/gameobject_chest.toml"),
        trace: include_str!("../traces/gameobject_chest.json"),
    },
    Entry {
        id: "gameobject_cleanup",
        scenario: include_str!("../scenarios/gameobject_cleanup.toml"),
        trace: include_str!("../traces/gameobject_cleanup.json"),
    },
    Entry {
        id: "gameobject_goober",
        scenario: include_str!("../scenarios/gameobject_goober.toml"),
        trace: include_str!("../traces/gameobject_goober.json"),
    },
    Entry {
        id: "gameobject_interaction",
        scenario: include_str!("../scenarios/gameobject_interaction.toml"),
        trace: include_str!("../traces/gameobject_interaction.json"),
    },
    Entry {
        id: "gameobject_questgiver",
        scenario: include_str!("../scenarios/gameobject_questgiver.toml"),
        trace: include_str!("../traces/gameobject_questgiver.json"),
    },
    Entry {
        id: "gameobject_spell_focus",
        scenario: include_str!("../scenarios/gameobject_spell_focus.toml"),
        trace: include_str!("../traces/gameobject_spell_focus.json"),
    },
    Entry {
        id: "gameobject_world",
        scenario: include_str!("../scenarios/gameobject_world.toml"),
        trace: include_str!("../traces/gameobject_world.json"),
    },
    Entry {
        id: "gm_tickets",
        scenario: include_str!("../scenarios/gm_tickets.toml"),
        trace: include_str!("../traces/gm_tickets.json"),
    },
    Entry {
        id: "gossip_aura_conditions",
        scenario: include_str!("../scenarios/gossip_aura_conditions.toml"),
        trace: include_str!("../traces/gossip_aura_conditions.json"),
    },
    Entry {
        id: "gossip_conditions",
        scenario: include_str!("../scenarios/gossip_conditions.toml"),
        trace: include_str!("../traces/gossip_conditions.json"),
    },
    Entry {
        id: "gossip_dwarf_reset",
        scenario: include_str!("../scenarios/gossip_dwarf_reset.toml"),
        trace: include_str!("../traces/gossip_dwarf_reset.json"),
    },
    Entry {
        id: "gossip_event_conditions",
        scenario: include_str!("../scenarios/gossip_event_conditions.toml"),
        trace: include_str!("../traces/gossip_event_conditions.json"),
    },
    Entry {
        id: "gossip_greeting_conditions",
        scenario: include_str!("../scenarios/gossip_greeting_conditions.toml"),
        trace: include_str!("../traces/gossip_greeting_conditions.json"),
    },
    Entry {
        id: "gossip_holograms",
        scenario: include_str!("../scenarios/gossip_holograms.toml"),
        trace: include_str!("../traces/gossip_holograms.json"),
    },
    Entry {
        id: "gossip_mathredis",
        scenario: include_str!("../scenarios/gossip_mathredis.toml"),
        trace: include_str!("../traces/gossip_mathredis.json"),
    },
    Entry {
        id: "gossip_menu",
        scenario: include_str!("../scenarios/gossip_menu.toml"),
        trace: include_str!("../traces/gossip_menu.json"),
    },
    Entry {
        id: "gossip_nearby_condition",
        scenario: include_str!("../scenarios/gossip_nearby_condition.toml"),
        trace: include_str!("../traces/gossip_nearby_condition.json"),
    },
    Entry {
        id: "gossip_option_conditions",
        scenario: include_str!("../scenarios/gossip_option_conditions.toml"),
        trace: include_str!("../traces/gossip_option_conditions.json"),
    },
    Entry {
        id: "gossip_quest_item",
        scenario: include_str!("../scenarios/gossip_quest_item.toml"),
        trace: include_str!("../traces/gossip_quest_item.json"),
    },
    Entry {
        id: "gossip_service_options",
        scenario: include_str!("../scenarios/gossip_service_options.toml"),
        trace: include_str!("../traces/gossip_service_options.json"),
    },
    Entry {
        id: "gossip_skill_condition",
        scenario: include_str!("../scenarios/gossip_skill_condition.toml"),
        trace: include_str!("../traces/gossip_skill_condition.json"),
    },
    Entry {
        id: "gossip_state_conditions",
        scenario: include_str!("../scenarios/gossip_state_conditions.toml"),
        trace: include_str!("../traces/gossip_state_conditions.json"),
    },
    Entry {
        id: "gossip_world_conditions",
        scenario: include_str!("../scenarios/gossip_world_conditions.toml"),
        trace: include_str!("../traces/gossip_world_conditions.json"),
    },
    Entry {
        id: "guild_authority",
        scenario: include_str!("../scenarios/guild_authority.toml"),
        trace: include_str!("../traces/guild_authority.json"),
    },
    Entry {
        id: "guild_emblem",
        scenario: include_str!("../scenarios/guild_emblem.toml"),
        trace: include_str!("../traces/guild_emblem.json"),
    },
    Entry {
        id: "guild_membership",
        scenario: include_str!("../scenarios/guild_membership.toml"),
        trace: include_str!("../traces/guild_membership.json"),
    },
    Entry {
        id: "guild_petitions",
        scenario: include_str!("../scenarios/guild_petitions.toml"),
        trace: include_str!("../traces/guild_petitions.json"),
    },
    Entry {
        id: "guild_roster",
        scenario: include_str!("../scenarios/guild_roster.toml"),
        trace: include_str!("../traces/guild_roster.json"),
    },
    Entry {
        id: "home_binding",
        scenario: include_str!("../scenarios/home_binding.toml"),
        trace: include_str!("../traces/home_binding.json"),
    },
    Entry {
        id: "hunter_pet_happiness",
        scenario: include_str!("../scenarios/hunter_pet_happiness.toml"),
        trace: include_str!("../traces/hunter_pet_happiness.json"),
    },
    Entry {
        id: "hunter_pet_lifecycle",
        scenario: include_str!("../scenarios/hunter_pet_lifecycle.toml"),
        trace: include_str!("../traces/hunter_pet_lifecycle.json"),
    },
    Entry {
        id: "hunter_pet_rename",
        scenario: include_str!("../scenarios/hunter_pet_rename.toml"),
        trace: include_str!("../traces/hunter_pet_rename.json"),
    },
    Entry {
        id: "inn_rest_kill",
        scenario: include_str!("../scenarios/inn_rest_kill.toml"),
        trace: include_str!("../traces/inn_rest_kill.json"),
    },
    Entry {
        id: "inner_fire_ranged",
        scenario: include_str!("../scenarios/inner_fire_ranged.toml"),
        trace: include_str!("../traces/inner_fire_ranged.json"),
    },
    Entry {
        id: "inner_fire_strikes",
        scenario: include_str!("../scenarios/inner_fire_strikes.toml"),
        trace: include_str!("../traces/inner_fire_strikes.json"),
    },
    Entry {
        id: "inner_fire_swing",
        scenario: include_str!("../scenarios/inner_fire_swing.toml"),
        trace: include_str!("../traces/inner_fire_swing.json"),
    },
    Entry {
        id: "instance_reset",
        scenario: include_str!("../scenarios/instance_reset.toml"),
        trace: include_str!("../traces/instance_reset.json"),
    },
    Entry {
        id: "item_controls",
        scenario: include_str!("../scenarios/item_controls.toml"),
        trace: include_str!("../traces/item_controls.json"),
    },
    Entry {
        id: "item_enchant_bracer",
        scenario: include_str!("../scenarios/item_enchant_bracer.toml"),
        trace: include_str!("../traces/item_enchant_bracer.json"),
    },
    Entry {
        id: "item_hearthstone",
        scenario: include_str!("../scenarios/item_hearthstone.toml"),
        trace: include_str!("../traces/item_hearthstone.json"),
    },
    Entry {
        id: "item_inspection",
        scenario: include_str!("../scenarios/item_inspection.toml"),
        trace: include_str!("../traces/item_inspection.json"),
    },
    Entry {
        id: "item_sharpening_stone",
        scenario: include_str!("../scenarios/item_sharpening_stone.toml"),
        trace: include_str!("../traces/item_sharpening_stone.json"),
    },
    Entry {
        id: "item_use",
        scenario: include_str!("../scenarios/item_use.toml"),
        trace: include_str!("../traces/item_use.json"),
    },
    Entry {
        id: "kill_bogling",
        scenario: include_str!("../scenarios/kill_bogling.toml"),
        trace: include_str!("../traces/kill_bogling.json"),
    },
    Entry {
        id: "legacy_macro_request",
        scenario: include_str!("../scenarios/legacy_macro_request.toml"),
        trace: include_str!("../traces/legacy_macro_request.json"),
    },
    Entry {
        id: "legacy_motion_controls",
        scenario: include_str!("../scenarios/legacy_motion_controls.toml"),
        trace: include_str!("../traces/legacy_motion_controls.json"),
    },
    Entry {
        id: "legacy_session_requests",
        scenario: include_str!("../scenarios/legacy_session_requests.toml"),
        trace: include_str!("../traces/legacy_session_requests.json"),
    },
    Entry {
        id: "legacy_spell_controls",
        scenario: include_str!("../scenarios/legacy_spell_controls.toml"),
        trace: include_str!("../traces/legacy_spell_controls.json"),
    },
    Entry {
        id: "level_sarkoth",
        scenario: include_str!("../scenarios/level_sarkoth.toml"),
        trace: include_str!("../traces/level_sarkoth.json"),
    },
    Entry {
        id: "lfg_preferences",
        scenario: include_str!("../scenarios/lfg_preferences.toml"),
        trace: include_str!("../traces/lfg_preferences.json"),
    },
    Entry {
        id: "loot_collection",
        scenario: include_str!("../scenarios/loot_collection.toml"),
        trace: include_str!("../traces/loot_collection.json"),
    },
    Entry {
        id: "loot_dig_rat",
        scenario: include_str!("../scenarios/loot_dig_rat.toml"),
        trace: include_str!("../traces/loot_dig_rat.json"),
    },
    Entry {
        id: "loot_dragons_eye",
        scenario: include_str!("../scenarios/loot_dragons_eye.toml"),
        trace: include_str!("../traces/loot_dragons_eye.json"),
    },
    Entry {
        id: "loot_muddy_churning_waters",
        scenario: include_str!("../scenarios/loot_muddy_churning_waters.toml"),
        trace: include_str!("../traces/loot_muddy_churning_waters.json"),
    },
    Entry {
        id: "loot_plugger_spazzring",
        scenario: include_str!("../scenarios/loot_plugger_spazzring.toml"),
        trace: include_str!("../traces/loot_plugger_spazzring.json"),
    },
    Entry {
        id: "loot_weavil_control",
        scenario: include_str!("../scenarios/loot_weavil_control.toml"),
        trace: include_str!("../traces/loot_weavil_control.json"),
    },
    Entry {
        id: "loot_weavil_diary",
        scenario: include_str!("../scenarios/loot_weavil_diary.toml"),
        trace: include_str!("../traces/loot_weavil_diary.json"),
    },
    Entry {
        id: "lottery_requests",
        scenario: include_str!("../scenarios/lottery_requests.toml"),
        trace: include_str!("../traces/lottery_requests.json"),
    },
    Entry {
        id: "mail_delivery",
        scenario: include_str!("../scenarios/mail_delivery.toml"),
        trace: include_str!("../traces/mail_delivery.json"),
    },
    Entry {
        id: "mailbox",
        scenario: include_str!("../scenarios/mailbox.toml"),
        trace: include_str!("../traces/mailbox.json"),
    },
    Entry {
        id: "map_and_trigger_rules",
        scenario: include_str!("../scenarios/map_and_trigger_rules.toml"),
        trace: include_str!("../traces/map_and_trigger_rules.json"),
    },
    Entry {
        id: "meeting_stone",
        scenario: include_str!("../scenarios/meeting_stone.toml"),
        trace: include_str!("../traces/meeting_stone.json"),
    },
    Entry {
        id: "minigame_requests",
        scenario: include_str!("../scenarios/minigame_requests.toml"),
        trace: include_str!("../traces/minigame_requests.json"),
    },
    Entry {
        id: "mount_flourish",
        scenario: include_str!("../scenarios/mount_flourish.toml"),
        trace: include_str!("../traces/mount_flourish.json"),
    },
    Entry {
        id: "movement_receipts",
        scenario: include_str!("../scenarios/movement_receipts.toml"),
        trace: include_str!("../traces/movement_receipts.json"),
    },
    Entry {
        id: "operator_commands",
        scenario: include_str!("../scenarios/operator_commands.toml"),
        trace: include_str!("../traces/operator_commands.json"),
    },
    Entry {
        id: "parry_both_strikes",
        scenario: include_str!("../scenarios/parry_both_strikes.toml"),
        trace: include_str!("../traces/parry_both_strikes.json"),
    },
    Entry {
        id: "party_leadership",
        scenario: include_str!("../scenarios/party_leadership.toml"),
        trace: include_str!("../traces/party_leadership.json"),
    },
    Entry {
        id: "party_membership",
        scenario: include_str!("../scenarios/party_membership.toml"),
        trace: include_str!("../traces/party_membership.json"),
    },
    Entry {
        id: "party_status",
        scenario: include_str!("../scenarios/party_status.toml"),
        trace: include_str!("../traces/party_status.json"),
    },
    Entry {
        id: "pet_commands",
        scenario: include_str!("../scenarios/pet_commands.toml"),
        trace: include_str!("../traces/pet_commands.json"),
    },
    Entry {
        id: "pet_debug_controls",
        scenario: include_str!("../scenarios/pet_debug_controls.toml"),
        trace: include_str!("../traces/pet_debug_controls.json"),
    },
    Entry {
        id: "pet_stables",
        scenario: include_str!("../scenarios/pet_stables.toml"),
        trace: include_str!("../traces/pet_stables.json"),
    },
    Entry {
        id: "plaguelands_towers",
        scenario: include_str!("../scenarios/plaguelands_towers.toml"),
        trace: include_str!("../traces/plaguelands_towers.json"),
    },
    Entry {
        id: "portal_entry",
        scenario: include_str!("../scenarios/portal_entry.toml"),
        trace: include_str!("../traces/portal_entry.json"),
    },
    Entry {
        id: "portal_rank_condition",
        scenario: include_str!("../scenarios/portal_rank_condition.toml"),
        trace: include_str!("../traces/portal_rank_condition.json"),
    },
    Entry {
        id: "profession_alchemy",
        scenario: include_str!("../scenarios/profession_alchemy.toml"),
        trace: include_str!("../traces/profession_alchemy.json"),
    },
    Entry {
        id: "profession_blacksmithing",
        scenario: include_str!("../scenarios/profession_blacksmithing.toml"),
        trace: include_str!("../traces/profession_blacksmithing.json"),
    },
    Entry {
        id: "profession_cooking",
        scenario: include_str!("../scenarios/profession_cooking.toml"),
        trace: include_str!("../traces/profession_cooking.json"),
    },
    Entry {
        id: "profession_enchanting",
        scenario: include_str!("../scenarios/profession_enchanting.toml"),
        trace: include_str!("../traces/profession_enchanting.json"),
    },
    Entry {
        id: "profession_engineering",
        scenario: include_str!("../scenarios/profession_engineering.toml"),
        trace: include_str!("../traces/profession_engineering.json"),
    },
    Entry {
        id: "profession_leatherworking",
        scenario: include_str!("../scenarios/profession_leatherworking.toml"),
        trace: include_str!("../traces/profession_leatherworking.json"),
    },
    Entry {
        id: "profession_tailoring",
        scenario: include_str!("../scenarios/profession_tailoring.toml"),
        trace: include_str!("../traces/profession_tailoring.json"),
    },
    Entry {
        id: "pvp_debug_controls",
        scenario: include_str!("../scenarios/pvp_debug_controls.toml"),
        trace: include_str!("../traces/pvp_debug_controls.json"),
    },
    Entry {
        id: "pvp_flags_and_honor",
        scenario: include_str!("../scenarios/pvp_flags_and_honor.toml"),
        trace: include_str!("../traces/pvp_flags_and_honor.json"),
    },
    Entry {
        id: "quest_alive_condition",
        scenario: include_str!("../scenarios/quest_alive_condition.toml"),
        trace: include_str!("../traces/quest_alive_condition.json"),
    },
    Entry {
        id: "quest_area_condition",
        scenario: include_str!("../scenarios/quest_area_condition.toml"),
        trace: include_str!("../traces/quest_area_condition.json"),
    },
    Entry {
        id: "quest_aurora_book",
        scenario: include_str!("../scenarios/quest_aurora_book.toml"),
        trace: include_str!("../traces/quest_aurora_book.json"),
    },
    Entry {
        id: "quest_cave_mushrooms_turn",
        scenario: include_str!("../scenarios/quest_cave_mushrooms_turn.toml"),
        trace: include_str!("../traces/quest_cave_mushrooms_turn.json"),
    },
    Entry {
        id: "quest_completion",
        scenario: include_str!("../scenarios/quest_completion.toml"),
        trace: include_str!("../traces/quest_completion.json"),
    },
    Entry {
        id: "quest_creature_credit",
        scenario: include_str!("../scenarios/quest_creature_credit.toml"),
        trace: include_str!("../traces/quest_creature_credit.json"),
    },
    Entry {
        id: "quest_dalin_projection",
        scenario: include_str!("../scenarios/quest_dalin_projection.toml"),
        trace: include_str!("../traces/quest_dalin_projection.json"),
    },
    Entry {
        id: "quest_debug_controls",
        scenario: include_str!("../scenarios/quest_debug_controls.toml"),
        trace: include_str!("../traces/quest_debug_controls.json"),
    },
    Entry {
        id: "quest_demon_seed_hall",
        scenario: include_str!("../scenarios/quest_demon_seed_hall.toml"),
        trace: include_str!("../traces/quest_demon_seed_hall.json"),
    },
    Entry {
        id: "quest_item_payment",
        scenario: include_str!("../scenarios/quest_item_payment.toml"),
        trace: include_str!("../traces/quest_item_payment.json"),
    },
    Entry {
        id: "quest_keeshan",
        scenario: include_str!("../scenarios/quest_keeshan.toml"),
        trace: include_str!("../traces/quest_keeshan.json"),
    },
    Entry {
        id: "quest_keeshan_respawn",
        scenario: include_str!("../scenarios/quest_keeshan_respawn.toml"),
        trace: include_str!("../traces/quest_keeshan_respawn.json"),
    },
    Entry {
        id: "quest_log",
        scenario: include_str!("../scenarios/quest_log.toml"),
        trace: include_str!("../traces/quest_log.json"),
    },
    Entry {
        id: "quest_lore_event",
        scenario: include_str!("../scenarios/quest_lore_event.toml"),
        trace: include_str!("../traces/quest_lore_event.json"),
    },
    Entry {
        id: "quest_morrison",
        scenario: include_str!("../scenarios/quest_morrison.toml"),
        trace: include_str!("../traces/quest_morrison.json"),
    },
    Entry {
        id: "quest_offers",
        scenario: include_str!("../scenarios/quest_offers.toml"),
        trace: include_str!("../traces/quest_offers.json"),
    },
    Entry {
        id: "quest_pamela_doll",
        scenario: include_str!("../scenarios/quest_pamela_doll.toml"),
        trace: include_str!("../traces/quest_pamela_doll.json"),
    },
    Entry {
        id: "quest_progress",
        scenario: include_str!("../scenarios/quest_progress.toml"),
        trace: include_str!("../traces/quest_progress.json"),
    },
    Entry {
        id: "quest_pyrewood",
        scenario: include_str!("../scenarios/quest_pyrewood.toml"),
        trace: include_str!("../traces/quest_pyrewood.json"),
    },
    Entry {
        id: "quest_reward",
        scenario: include_str!("../scenarios/quest_reward.toml"),
        trace: include_str!("../traces/quest_reward.json"),
    },
    Entry {
        id: "quest_ruul_door",
        scenario: include_str!("../scenarios/quest_ruul_door.toml"),
        trace: include_str!("../traces/quest_ruul_door.json"),
    },
    Entry {
        id: "quest_sharing",
        scenario: include_str!("../scenarios/quest_sharing.toml"),
        trace: include_str!("../traces/quest_sharing.json"),
    },
    Entry {
        id: "quest_spectral_lockbox",
        scenario: include_str!("../scenarios/quest_spectral_lockbox.toml"),
        trace: include_str!("../traces/quest_spectral_lockbox.json"),
    },
    Entry {
        id: "quest_tammra_reload",
        scenario: include_str!("../scenarios/quest_tammra_reload.toml"),
        trace: include_str!("../traces/quest_tammra_reload.json"),
    },
    Entry {
        id: "quest_tammra_sapling",
        scenario: include_str!("../scenarios/quest_tammra_sapling.toml"),
        trace: include_str!("../traces/quest_tammra_sapling.json"),
    },
    Entry {
        id: "quest_zamek",
        scenario: include_str!("../scenarios/quest_zamek.toml"),
        trace: include_str!("../traces/quest_zamek.json"),
    },
    Entry {
        id: "raid_management",
        scenario: include_str!("../scenarios/raid_management.toml"),
        trace: include_str!("../traces/raid_management.json"),
    },
    Entry {
        id: "readable_pages",
        scenario: include_str!("../scenarios/readable_pages.toml"),
        trace: include_str!("../traces/readable_pages.json"),
    },
    Entry {
        id: "rear_offhand_swing",
        scenario: include_str!("../scenarios/rear_offhand_swing.toml"),
        trace: include_str!("../traces/rear_offhand_swing.json"),
    },
    Entry {
        id: "reflect_magic",
        scenario: include_str!("../scenarios/reflect_magic.toml"),
        trace: include_str!("../traces/reflect_magic.json"),
    },
    Entry {
        id: "remote_camera",
        scenario: include_str!("../scenarios/remote_camera.toml"),
        trace: include_str!("../traces/remote_camera.json"),
    },
    Entry {
        id: "repeated_tidal_stun",
        scenario: include_str!("../scenarios/repeated_tidal_stun.toml"),
        trace: include_str!("../traces/repeated_tidal_stun.json"),
    },
    Entry {
        id: "reputation_gain",
        scenario: include_str!("../scenarios/reputation_gain.toml"),
        trace: include_str!("../traces/reputation_gain.json"),
    },
    Entry {
        id: "seal_swing",
        scenario: include_str!("../scenarios/seal_swing.toml"),
        trace: include_str!("../traces/seal_swing.json"),
    },
    Entry {
        id: "silithyst_competition",
        scenario: include_str!("../scenarios/silithyst_competition.toml"),
        trace: include_str!("../traces/silithyst_competition.json"),
    },
    Entry {
        id: "skill_enchant_bracer",
        scenario: include_str!("../scenarios/skill_enchant_bracer.toml"),
        trace: include_str!("../traces/skill_enchant_bracer.json"),
    },
    Entry {
        id: "skill_unlearning",
        scenario: include_str!("../scenarios/skill_unlearning.toml"),
        trace: include_str!("../traces/skill_unlearning.json"),
    },
    Entry {
        id: "soul_siphon_kill",
        scenario: include_str!("../scenarios/soul_siphon_kill.toml"),
        trace: include_str!("../traces/soul_siphon_kill.json"),
    },
    Entry {
        id: "spell_area_empty",
        scenario: include_str!("../scenarios/spell_area_empty.toml"),
        trace: include_str!("../traces/spell_area_empty.json"),
    },
    Entry {
        id: "spell_astral_recall",
        scenario: include_str!("../scenarios/spell_astral_recall.toml"),
        trace: include_str!("../traces/spell_astral_recall.json"),
    },
    Entry {
        id: "spell_backstab",
        scenario: include_str!("../scenarios/spell_backstab.toml"),
        trace: include_str!("../traces/spell_backstab.json"),
    },
    Entry {
        id: "spell_bloodrage",
        scenario: include_str!("../scenarios/spell_bloodrage.toml"),
        trace: include_str!("../traces/spell_bloodrage.json"),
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
        id: "spell_channel_drain_mana",
        scenario: include_str!("../scenarios/spell_channel_drain_mana.toml"),
        trace: include_str!("../traces/spell_channel_drain_mana.json"),
    },
    Entry {
        id: "spell_curse_replacement",
        scenario: include_str!("../scenarios/spell_curse_replacement.toml"),
        trace: include_str!("../traces/spell_curse_replacement.json"),
    },
    Entry {
        id: "spell_direct_damage_outcomes",
        scenario: include_str!("../scenarios/spell_direct_damage_outcomes.toml"),
        trace: include_str!("../traces/spell_direct_damage_outcomes.json"),
    },
    Entry {
        id: "spell_drain_life",
        scenario: include_str!("../scenarios/spell_drain_life.toml"),
        trace: include_str!("../traces/spell_drain_life.json"),
    },
    Entry {
        id: "spell_drain_soul",
        scenario: include_str!("../scenarios/spell_drain_soul.toml"),
        trace: include_str!("../traces/spell_drain_soul.json"),
    },
    Entry {
        id: "spell_druid_buffs",
        scenario: include_str!("../scenarios/spell_druid_buffs.toml"),
        trace: include_str!("../traces/spell_druid_buffs.json"),
    },
    Entry {
        id: "spell_hallow_buffs",
        scenario: include_str!("../scenarios/spell_hallow_buffs.toml"),
        trace: include_str!("../traces/spell_hallow_buffs.json"),
    },
    Entry {
        id: "spell_healing_circle",
        scenario: include_str!("../scenarios/spell_healing_circle.toml"),
        trace: include_str!("../traces/spell_healing_circle.json"),
    },
    Entry {
        id: "spell_health_funnel",
        scenario: include_str!("../scenarios/spell_health_funnel.toml"),
        trace: include_str!("../traces/spell_health_funnel.json"),
    },
    Entry {
        id: "spell_hex_of_weakness",
        scenario: include_str!("../scenarios/spell_hex_of_weakness.toml"),
        trace: include_str!("../traces/spell_hex_of_weakness.json"),
    },
    Entry {
        id: "spell_hunter_tracking",
        scenario: include_str!("../scenarios/spell_hunter_tracking.toml"),
        trace: include_str!("../traces/spell_hunter_tracking.json"),
    },
    Entry {
        id: "spell_hunter_trap",
        scenario: include_str!("../scenarios/spell_hunter_trap.toml"),
        trace: include_str!("../traces/spell_hunter_trap.json"),
    },
    Entry {
        id: "spell_ignite_mana",
        scenario: include_str!("../scenarios/spell_ignite_mana.toml"),
        trace: include_str!("../traces/spell_ignite_mana.json"),
    },
    Entry {
        id: "spell_insect_swarm",
        scenario: include_str!("../scenarios/spell_insect_swarm.toml"),
        trace: include_str!("../traces/spell_insect_swarm.json"),
    },
    Entry {
        id: "spell_kick",
        scenario: include_str!("../scenarios/spell_kick.toml"),
        trace: include_str!("../traces/spell_kick.json"),
    },
    Entry {
        id: "spell_learning_links",
        scenario: include_str!("../scenarios/spell_learning_links.toml"),
        trace: include_str!("../traces/spell_learning_links.json"),
    },
    Entry {
        id: "spell_mage_buffs",
        scenario: include_str!("../scenarios/spell_mage_buffs.toml"),
        trace: include_str!("../traces/spell_mage_buffs.json"),
    },
    Entry {
        id: "spell_mage_shields",
        scenario: include_str!("../scenarios/spell_mage_shields.toml"),
        trace: include_str!("../traces/spell_mage_shields.json"),
    },
    Entry {
        id: "spell_mind_soothe",
        scenario: include_str!("../scenarios/spell_mind_soothe.toml"),
        trace: include_str!("../traces/spell_mind_soothe.json"),
    },
    Entry {
        id: "spell_overwhelming_musk",
        scenario: include_str!("../scenarios/spell_overwhelming_musk.toml"),
        trace: include_str!("../traces/spell_overwhelming_musk.json"),
    },
    Entry {
        id: "spell_paladin_aura",
        scenario: include_str!("../scenarios/spell_paladin_aura.toml"),
        trace: include_str!("../traces/spell_paladin_aura.json"),
    },
    Entry {
        id: "spell_paladin_protection",
        scenario: include_str!("../scenarios/spell_paladin_protection.toml"),
        trace: include_str!("../traces/spell_paladin_protection.json"),
    },
    Entry {
        id: "spell_phasing_stealth",
        scenario: include_str!("../scenarios/spell_phasing_stealth.toml"),
        trace: include_str!("../traces/spell_phasing_stealth.json"),
    },
    Entry {
        id: "spell_polymorph",
        scenario: include_str!("../scenarios/spell_polymorph.toml"),
        trace: include_str!("../traces/spell_polymorph.json"),
    },
    Entry {
        id: "spell_priest_buffs",
        scenario: include_str!("../scenarios/spell_priest_buffs.toml"),
        trace: include_str!("../traces/spell_priest_buffs.json"),
    },
    Entry {
        id: "spell_priest_defenses",
        scenario: include_str!("../scenarios/spell_priest_defenses.toml"),
        trace: include_str!("../traces/spell_priest_defenses.json"),
    },
    Entry {
        id: "spell_radiation_cloud",
        scenario: include_str!("../scenarios/spell_radiation_cloud.toml"),
        trace: include_str!("../traces/spell_radiation_cloud.json"),
    },
    Entry {
        id: "spell_totem_elements",
        scenario: include_str!("../scenarios/spell_totem_elements.toml"),
        trace: include_str!("../traces/spell_totem_elements.json"),
    },
    Entry {
        id: "spell_vampiric_embrace_heal",
        scenario: include_str!("../scenarios/spell_vampiric_embrace_heal.toml"),
        trace: include_str!("../traces/spell_vampiric_embrace_heal.json"),
    },
    Entry {
        id: "spell_vanish",
        scenario: include_str!("../scenarios/spell_vanish.toml"),
        trace: include_str!("../traces/spell_vanish.json"),
    },
    Entry {
        id: "spell_warlock_senses",
        scenario: include_str!("../scenarios/spell_warlock_senses.toml"),
        trace: include_str!("../traces/spell_warlock_senses.json"),
    },
    Entry {
        id: "spell_whirlwind",
        scenario: include_str!("../scenarios/spell_whirlwind.toml"),
        trace: include_str!("../traces/spell_whirlwind.json"),
    },
    Entry {
        id: "stand_state",
        scenario: include_str!("../scenarios/stand_state.toml"),
        trace: include_str!("../traces/stand_state.json"),
    },
    Entry {
        id: "stun_effect_immunity",
        scenario: include_str!("../scenarios/stun_effect_immunity.toml"),
        trace: include_str!("../traces/stun_effect_immunity.json"),
    },
    Entry {
        id: "summon_ritual_accept",
        scenario: include_str!("../scenarios/summon_ritual_accept.toml"),
        trace: include_str!("../traces/summon_ritual_accept.json"),
    },
    Entry {
        id: "talent_learning",
        scenario: include_str!("../scenarios/talent_learning.toml"),
        trace: include_str!("../traces/talent_learning.json"),
    },
    Entry {
        id: "taxi_chains",
        scenario: include_str!("../scenarios/taxi_chains.toml"),
        trace: include_str!("../traces/taxi_chains.json"),
    },
    Entry {
        id: "taxi_node_controls",
        scenario: include_str!("../scenarios/taxi_node_controls.toml"),
        trace: include_str!("../traces/taxi_node_controls.json"),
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
        id: "ticket_administration",
        scenario: include_str!("../scenarios/ticket_administration.toml"),
        trace: include_str!("../traces/ticket_administration.json"),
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
        id: "transport_boarding",
        scenario: include_str!("../scenarios/transport_boarding.toml"),
        trace: include_str!("../traces/transport_boarding.json"),
    },
    Entry {
        id: "transport_movement",
        scenario: include_str!("../scenarios/transport_movement.toml"),
        trace: include_str!("../traces/transport_movement.json"),
    },
    Entry {
        id: "transport_passenger",
        scenario: include_str!("../scenarios/transport_passenger.toml"),
        trace: include_str!("../traces/transport_passenger.json"),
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
        id: "unavailable_pet_controls",
        scenario: include_str!("../scenarios/unavailable_pet_controls.toml"),
        trace: include_str!("../traces/unavailable_pet_controls.json"),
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
        id: "who_search",
        scenario: include_str!("../scenarios/who_search.toml"),
        trace: include_str!("../traces/who_search.json"),
    },
    Entry {
        id: "wisdom_strike",
        scenario: include_str!("../scenarios/wisdom_strike.toml"),
        trace: include_str!("../traces/wisdom_strike.json"),
    },
    Entry {
        id: "world_controls",
        scenario: include_str!("../scenarios/world_controls.toml"),
        trace: include_str!("../traces/world_controls.json"),
    },
    Entry {
        id: "world_entry",
        scenario: include_str!("../scenarios/world_entry.toml"),
        trace: include_str!("../traces/world_entry.json"),
    },
    Entry {
        id: "world_loot",
        scenario: include_str!("../scenarios/world_loot.toml"),
        trace: include_str!("../traces/world_loot.json"),
    },
    Entry {
        id: "world_queries",
        scenario: include_str!("../scenarios/world_queries.toml"),
        trace: include_str!("../traces/world_queries.json"),
    },
    Entry {
        id: "world_state_controls",
        scenario: include_str!("../scenarios/world_state_controls.toml"),
        trace: include_str!("../traces/world_state_controls.json"),
    },
    Entry {
        id: "wyvern_break",
        scenario: include_str!("../scenarios/wyvern_break.toml"),
        trace: include_str!("../traces/wyvern_break.json"),
    },
    Entry {
        id: "zone_weather",
        scenario: include_str!("../scenarios/zone_weather.toml"),
        trace: include_str!("../traces/zone_weather.json"),
    },
];

pub fn get(id: &str) -> Result<GoldenTrace> {
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.id == id)
        .context("unknown scenario id")?;
    GoldenTrace::new(entry.scenario, Trace::parse(entry.trace.as_bytes())?)
}
