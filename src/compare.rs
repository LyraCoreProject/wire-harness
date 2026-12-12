use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::scenario::{
    identifier, ClientPacket, FixtureVerb, Observation, Position, Scenario, SessionAction, Stream,
    Target,
};
use crate::trace::{GoldenTrace, Header, RecordedField as Field, RecordedPacket, Trace};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RandomRange {
    Unsigned { minimum: u64, maximum: u64 },
    Signed { minimum: i64, maximum: i64 },
    Float { minimum: f64, maximum: f64 },
    SingleUnsignedObject { choices: Vec<BTreeMap<String, u64>> },
}

impl RandomRange {
    fn valid(&self) -> bool {
        match self {
            Self::SingleUnsignedObject { choices } => choices.first().is_some_and(|first| {
                !first.is_empty()
                    && first.keys().all(|key| identifier(key))
                    && choices.iter().all(|choice| choice.keys().eq(first.keys()))
                    && choices.iter().collect::<BTreeSet<_>>().len() == choices.len()
            }),
            Self::Unsigned { minimum, maximum } => minimum <= maximum,
            Self::Signed { minimum, maximum } => minimum <= maximum,
            Self::Float { minimum, maximum } => {
                minimum.is_finite() && maximum.is_finite() && minimum <= maximum
            }
        }
    }

    fn contains(&self, value: &Field) -> bool {
        match (self, value) {
            (Self::SingleUnsignedObject { choices }, Field::List(items)) => {
                let [Field::Object(item)] = items.as_slice() else {
                    return false;
                };
                choices.iter().any(|choice| {
                    choice.len() == item.len()
                        && choice
                            .iter()
                            .all(|(key, value)| item.get(key) == Some(&Field::Unsigned(*value)))
                })
            }
            (Self::Unsigned { minimum, maximum }, Field::Unsigned(value)) => {
                (minimum..=maximum).contains(&value)
            }
            (Self::Signed { minimum, maximum }, Field::Signed(value)) => {
                (minimum..=maximum).contains(&value)
            }
            (Self::Float { minimum, maximum }, Field::Float(value)) => {
                (minimum..=maximum).contains(&value)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RandomRule {
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub character: Option<String>,
    pub opcode: u16,
    pub path: Vec<String>,
    pub range: RandomRange,
    /// Another random rule whose matched value this field must repeat, in both traces, for the
    /// same Character: for example, the coinage credited from a loot window's rolled gold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnexpectedPacketRule {
    pub name: String,
    pub reason: String,
    pub checkpoint: String,
    #[serde(default)]
    pub character: Option<String>,
    pub opcode: u16,
    #[serde(default)]
    pub subject_guid_high: Option<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldRule {
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub character: Option<String>,
    pub opcode: u16,
    pub path: Vec<String>,
}

impl FieldRule {
    /// The high word's path when this rule names the low word of an update field that holds a GUID.
    pub(crate) fn guid_high_path(&self) -> Option<Vec<String>> {
        if self.opcode != 0x00a9
            || self.path.len() != 4
            || self.path[..3] != ["objects", "0", "values"]
        {
            return None;
        }
        // Build 5875: UNIT_FIELD_TARGET is 16, UNIT_FIELD_CHANNEL_OBJECT is 20 and the inventory
        // GUID pairs occupy update fields 486 through 711.
        let low: u16 = self.path[3].strip_prefix("field_")?.parse().ok()?;
        let inventory = (486..=710).contains(&low) && low % 2 == 0;
        if !inventory && !matches!(low, 16 | 20) {
            return None;
        }
        let mut path = self.path.clone();
        path[3] = format!("field_{}", low + 1);
        Some(path)
    }

    /// A target or channel object rule. Other object types reuse these field numbers, so it binds
    /// only a unit's complete GUID and every other value stays exact.
    fn is_unit_link(&self) -> bool {
        self.guid_high_path().is_some() && matches!(self.path[3].as_str(), "field_16" | "field_20")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToleranceRule {
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub character: Option<String>,
    pub opcode: u16,
    pub path: Vec<String>,
    #[serde(default)]
    pub packet_index: Option<usize>,
    pub tolerance: f64,
}

impl ToleranceRule {
    fn matches(&self, expected: &Field, actual: &Field) -> bool {
        match (expected, actual) {
            (Field::TimeMs(e), Field::TimeMs(a)) | (Field::Unsigned(e), Field::Unsigned(a)) => {
                e.abs_diff(*a) as f64 <= self.tolerance
            }
            (Field::Float(e), Field::Float(a)) => (e - a).abs() <= self.tolerance,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockRule {
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub character: Option<String>,
    pub opcode: u16,
    pub path: Vec<String>,
    pub tolerance_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateValueExclusion {
    pub name: String,
    pub reason: String,
    pub character: String,
    pub first: u16,
    pub last: u16,
}

impl CreateValueExclusion {
    pub(crate) fn contains(&self, character: Option<&str>, field: &str) -> bool {
        character == Some(self.character.as_str())
            && field
                .strip_prefix("field_")
                .and_then(|field| field.parse::<u16>().ok())
                .is_some_and(|field| (self.first..=self.last).contains(&field))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterScope {
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub all_characters: bool,
    /// Keeps every object's updates, split per field like the Character's, so that how the server
    /// batches several objects into packets is not compared.
    #[serde(default)]
    pub all_objects: bool,
    /// One server tick names the Characters it updates in no fixed order, so each Character's
    /// VALUES updates form their own ordered sequence.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unordered_characters: bool,
    /// Has no effect: the comparison always leaves moving transports out (see
    /// `strip_transports`). Accepted because changing a committed scenario's text changes the
    /// scenario hash its Golden Trace records.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exclude_transports: bool,
    #[serde(default)]
    pub creates_only: bool,
    #[serde(default)]
    pub exclude_self_for: Vec<String>,
    #[serde(default)]
    pub exclude_create_values: Vec<CreateValueExclusion>,
    pub packets: Vec<PacketSubjects>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PacketSubjects {
    pub opcode: u16,
    pub paths: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PacketTimingRule {
    #[serde(default)]
    pub values_only: bool,
    #[serde(default)]
    pub creates_only: bool,
    #[serde(default)]
    pub path: Vec<String>,
    pub name: String,
    pub reason: String,
    #[serde(default)]
    pub character: Option<String>,
    pub opcode: u16,
    pub tolerance_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquivalenceRules {
    #[serde(default)]
    pub identities: Vec<FieldRule>,
    #[serde(default)]
    pub clocks: Vec<ClockRule>,
    #[serde(default)]
    pub data_fields: Vec<FieldRule>,
    #[serde(default)]
    pub tolerances: Vec<ToleranceRule>,
    #[serde(default)]
    pub packet_timing: Vec<PacketTimingRule>,
    #[serde(default)]
    pub character_scope: Option<CharacterScope>,
    pub time_tolerance_ms: u64,
    pub wall_clock_tolerance_ms: u64,
    #[serde(default)]
    pub random: Vec<RandomRule>,
    #[serde(default)]
    pub unexpected_packets: Vec<UnexpectedPacketRule>,
}

impl EquivalenceRules {
    pub fn validate(&self) -> Result<()> {
        let mut paths = BTreeSet::new();
        let mut names = BTreeSet::from(["time_tolerance_ms", "stream_interleaving"]);
        for rule in &self.random {
            ensure!(
                identifier(&rule.name) && names.insert(&rule.name),
                "invalid or duplicate rule name"
            );
            ensure!(
                !rule.reason.trim().is_empty() && rule.reason.len() <= 512,
                "rule needs a reason"
            );
            ensure!(
                !rule.path.is_empty() && rule.path.iter().all(|p| identifier(p)),
                "invalid rule path"
            );
            ensure!(
                rule.character.as_deref().map_or(true, identifier),
                "invalid rule Character"
            );
            ensure!(
                paths.insert((rule.opcode, rule.path.clone(), rule.character.clone())),
                "duplicate random field rule"
            );
            ensure!(rule.range.valid(), "invalid random range");
        }
        for rule in &self.random {
            if let Some(linked) = &rule.same_as {
                ensure!(
                    linked != &rule.name
                        && self
                            .random
                            .iter()
                            .any(|other| &other.name == linked && other.same_as.is_none()),
                    "random rule {} same_as must name another random rule without same_as",
                    rule.name
                );
            }
        }
        for (name, reason, opcode, path, character) in self
            .identities
            .iter()
            .chain(&self.data_fields)
            .map(|r| (&r.name, &r.reason, r.opcode, &r.path, &r.character))
            .chain(
                self.tolerances
                    .iter()
                    .map(|r| (&r.name, &r.reason, r.opcode, &r.path, &r.character)),
            )
            .chain(
                self.clocks
                    .iter()
                    .map(|r| (&r.name, &r.reason, r.opcode, &r.path, &r.character)),
            )
        {
            ensure!(
                identifier(name) && names.insert(name),
                "invalid or duplicate rule name"
            );
            ensure!(
                !reason.trim().is_empty() && reason.len() <= 512,
                "rule needs a reason"
            );
            ensure!(
                !path.is_empty() && path.iter().all(|p| identifier(p)),
                "invalid field rule path"
            );
            ensure!(
                character.as_deref().map_or(true, identifier),
                "invalid rule Character"
            );
            ensure!(
                paths.insert((opcode, path.clone(), character.clone())),
                "overlapping field rules"
            );
        }
        ensure!(
            self.tolerances
                .iter()
                .all(|rule| rule.tolerance.is_finite() && rule.tolerance >= 0.0),
            "invalid field tolerance"
        );
        ensure!(
            paths
                .iter()
                .all(|(opcode, path, character)| character.is_none()
                    || !paths.contains(&(*opcode, path.clone(), None))),
            "general and Character field rules overlap"
        );
        ensure!(
            self.tolerances
                .iter()
                .all(|rule| self.character_scope.is_none()
                    || rule.opcode != 169
                    || rule.packet_index.is_none()),
            "scoped object tolerances cannot select a packet index"
        );
        let mut timed = BTreeSet::new();
        for rule in &self.packet_timing {
            ensure!(
                identifier(&rule.name) && names.insert(&rule.name),
                "invalid or duplicate rule name"
            );
            ensure!(
                !rule.reason.trim().is_empty() && rule.reason.len() <= 512,
                "rule needs a reason"
            );
            ensure!(
                rule.path.iter().all(|part| identifier(part)),
                "invalid timing field path"
            );
            ensure!(
                rule.character.as_deref().map_or(true, identifier),
                "invalid rule Character"
            );
            ensure!(
                !rule.values_only
                    || (rule.opcode == 0x00a9
                        && rule.path.len() == 4
                        && rule.path[0] == "objects"
                        && rule.path[1].parse::<usize>().is_ok()
                        && rule.path[2] == "values"),
                "values_only timing requires an object VALUES field path"
            );
            ensure!(
                !rule.creates_only
                    || (rule.opcode == 0x00a9
                        && !rule.values_only
                        && rule.path.len() == 3
                        && rule.path[0] == "objects"
                        && rule.path[1].parse::<usize>().is_ok()
                        && rule.path[2] == "kind"),
                "creates_only timing requires an object kind field path"
            );
            ensure!(
                timed.insert((rule.opcode, rule.path.clone(), rule.character.clone())),
                "duplicate packet timing rule"
            );
        }
        ensure!(
            timed
                .iter()
                .all(|(opcode, path, character)| character.is_none()
                    || !timed.contains(&(*opcode, path.clone(), None))),
            "general and Character timing rules overlap"
        );
        if let Some(rule) = &self.character_scope {
            ensure!(
                identifier(&rule.name) && names.insert(&rule.name),
                "invalid or duplicate rule name"
            );
            ensure!(
                !rule.reason.trim().is_empty() && rule.reason.len() <= 512,
                "rule needs a reason"
            );
            for excluded in &rule.exclude_create_values {
                ensure!(
                    identifier(&excluded.name) && names.insert(&excluded.name),
                    "invalid or duplicate rule name"
                );
                ensure!(
                    !excluded.reason.trim().is_empty() && excluded.reason.len() <= 512,
                    "CREATE value exclusion needs a reason"
                );
                ensure!(
                    identifier(&excluded.character)
                        && excluded.first <= excluded.last
                        && excluded.last < 2048,
                    "invalid CREATE value exclusion"
                );
            }
            let recipients = &rule.exclude_self_for;
            ensure!(
                recipients.iter().all(|id| identifier(id))
                    && recipients.iter().collect::<BTreeSet<_>>().len() == recipients.len(),
                "invalid or duplicate scope Character"
            );
            let mut opcodes = BTreeSet::new();
            for packet in &rule.packets {
                ensure!(
                    packet.opcode != 0x00a9
                        && opcodes.insert(packet.opcode)
                        && !packet.paths.is_empty()
                        && packet.paths.iter().all(
                            |path| !path.is_empty() && path.iter().all(|part| identifier(part))
                        ),
                    "invalid packet subject paths"
                );
            }
        }
        let mut packets = BTreeSet::new();
        for rule in &self.unexpected_packets {
            ensure!(
                identifier(&rule.name) && names.insert(&rule.name),
                "invalid or duplicate rule name"
            );
            ensure!(
                !rule.reason.trim().is_empty() && rule.reason.len() <= 512,
                "rule needs a reason"
            );
            ensure!(identifier(&rule.checkpoint), "invalid rule checkpoint");
            ensure!(
                rule.character.as_deref().map_or(true, identifier),
                "invalid rule Character"
            );
            ensure!(
                packets.insert((&rule.checkpoint, &rule.character, rule.opcode)),
                "duplicate unexpected packet rule"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Difference {
    pub classification: DifferenceClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<String>,
    pub checkpoint: String,
    pub stream: Option<Stream>,
    pub packet_index: Option<usize>,
    pub field_path: Vec<String>,
    pub opcode: Option<u16>,
    pub deviations: Vec<AppliedDeviation>,
    pub rule: String,
    pub reason: String,
    pub expected: Option<Field>,
    pub actual: Option<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceClass {
    Rule,
    Data,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Comparison {
    pub differences: Vec<Difference>,
}

impl Comparison {
    pub fn deviation_count(&self) -> usize {
        self.differences
            .iter()
            .filter(|d| !d.deviations.is_empty())
            .count()
    }

    /// Data records remain listed; only rule differences make a comparison fail.
    pub fn is_match(&self) -> bool {
        self.rule_difference_count() == 0
    }

    pub fn rule_difference_count(&self) -> usize {
        self.differences
            .iter()
            .filter(|difference| difference.classification == DifferenceClass::Rule)
            .count()
    }

    pub fn data_difference_count(&self) -> usize {
        self.differences.len() - self.rule_difference_count()
    }
}

struct Comparator<'a> {
    rules: &'a EquivalenceRules,
    recorded_at: (u64, u64),
    expected_guids: BTreeMap<u64, u64>,
    actual_guids: BTreeMap<u64, u64>,
    used_random: BTreeSet<usize>,
    random_values: Vec<(usize, Location, Field, Field)>,
    identities: BTreeMap<(usize, Option<String>, u64), u64>,
    reverse_identities: BTreeMap<(usize, Option<String>, u64), u64>,
    used_identities: BTreeSet<usize>,
    clock_origins: BTreeMap<(usize, Option<String>), (u32, u32)>,
    used_clocks: BTreeSet<usize>,
    used_data_fields: BTreeSet<usize>,
    used_tolerances: BTreeSet<usize>,
    used_timing: BTreeSet<usize>,
    unmatched_opcodes: BTreeSet<(Option<String>, u16)>,
    unmatched_fields: BTreeSet<(Option<String>, u16, Vec<String>)>,
    differences: Vec<Difference>,
}

#[derive(Clone)]
struct Location {
    character: Option<String>,
    checkpoint: String,
    stream: Option<Stream>,
    packet_index: Option<usize>,
    path: Vec<String>,
    opcode: Option<u16>,
}

impl Location {
    fn child(&self, field: String) -> Self {
        let mut location = self.clone();
        location.path.push(field);
        location
    }
}

fn data_shape_matches(expected: &Field, actual: &Field) -> bool {
    match (expected, actual) {
        (Field::Unsigned(_), Field::Unsigned(_))
        | (Field::Signed(_), Field::Signed(_))
        | (Field::Float(_), Field::Float(_))
        | (Field::TextSha256(_), Field::TextSha256(_)) => true,
        (Field::Object(e), Field::Object(a)) => {
            e.keys().eq(a.keys())
                && e.iter()
                    .all(|(key, value)| data_shape_matches(value, &a[key]))
        }
        (Field::List(e), Field::List(a)) => {
            e.iter()
                .chain(a)
                .all(|value| data_shape_matches(value, value))
                && match (e.first(), a.first()) {
                    (Some(ef), Some(af)) => {
                        e.iter().all(|value| data_shape_matches(value, af))
                            && a.iter().all(|value| data_shape_matches(ef, value))
                    }
                    _ => true,
                }
        }
        _ => false,
    }
}

// See docs/traces.md for alignment ties and the bounded score cache.
fn align(
    expected: usize,
    actual: usize,
    score: impl Fn(usize, usize) -> Option<usize>,
) -> Vec<(Option<usize>, Option<usize>)> {
    // The search below finds an alignment with the most pairs. When every item can pair with the
    // one at its own index, all of them pair, and the diagonal is the only alignment that does.
    // So the answer is known without scoring every pair, which is what makes comparing a trace
    // with a copy of itself cheap.
    if expected == actual && (0..expected).all(|i| score(i, i).is_some()) {
        return (0..expected).map(|i| (Some(i), Some(i))).collect();
    }
    search_alignment(expected, actual, score)
}

fn search_alignment(
    expected: usize,
    actual: usize,
    score: impl Fn(usize, usize) -> Option<usize>,
) -> Vec<(Option<usize>, Option<usize>)> {
    let scores = expected
        .checked_mul(actual)
        .filter(|&count| count <= 1_048_576)
        .map(|_| {
            (0..expected)
                .flat_map(|i| (0..actual).map(move |j| (i, j)))
                .map(|(i, j)| score(i, j))
                .collect::<Vec<_>>()
        });
    let score = |i, j| match &scores {
        Some(scores) => scores[i * actual + j],
        None => score(i, j),
    };
    fn lengths(
        e: &[usize],
        a: &[usize],
        score: &impl Fn(usize, usize) -> Option<usize>,
    ) -> Vec<(usize, usize)> {
        let mut row = vec![(0, 0); a.len() + 1];
        for &ei in e {
            let mut diagonal = (0, 0);
            for (j, &ai) in a.iter().enumerate() {
                let previous = row[j + 1];
                let skipped = row[j].max(previous);
                row[j + 1] = match score(ei, ai) {
                    Some(quality) => skipped.max((diagonal.0 + 1, diagonal.1 + quality)),
                    None => skipped,
                };
                diagonal = previous;
            }
        }
        row
    }
    fn lcs(
        e: &[usize],
        a: &[usize],
        score: &impl Fn(usize, usize) -> Option<usize>,
        pairs: &mut Vec<(usize, usize)>,
    ) {
        if e.is_empty() || a.is_empty() {
            return;
        }
        if e.len() == 1 {
            if let Some((ai, _)) = a
                .iter()
                .rev()
                .filter_map(|&ai| score(e[0], ai).map(|quality| (ai, quality)))
                .max_by_key(|(_, quality)| *quality)
            {
                pairs.push((e[0], ai));
            }
            return;
        }
        let middle = e.len() / 2;
        let left = lengths(&e[..middle], a, score);
        let right = lengths(
            &e[middle..].iter().copied().rev().collect::<Vec<_>>(),
            &a.iter().copied().rev().collect::<Vec<_>>(),
            score,
        );
        let split = (0..=a.len())
            .max_by_key(|&i| {
                (
                    left[i].0 + right[a.len() - i].0,
                    left[i].1 + right[a.len() - i].1,
                    i,
                )
            })
            .unwrap();
        drop(left);
        drop(right);
        lcs(&e[..middle], &a[..split], score, pairs);
        lcs(&e[middle..], &a[split..], score, pairs);
    }
    let mut pairs = Vec::new();
    lcs(
        &(0..expected).collect::<Vec<_>>(),
        &(0..actual).collect::<Vec<_>>(),
        &score,
        &mut pairs,
    );
    let mut result = Vec::new();
    let (mut ei, mut ai) = (0, 0);
    for (e, a) in pairs.into_iter().chain([(expected, actual)]) {
        result.extend((ei..e).map(|i| (Some(i), None)));
        result.extend((ai..a).map(|i| (None, Some(i))));
        if e < expected {
            result.push((Some(e), Some(a)));
        }
        ei = e + 1;
        ai = a + 1;
    }
    result
}

fn equal_field(expected: &Field, actual: &Field) -> usize {
    match (expected, actual) {
        (Field::Guid(_), Field::Guid(_)) => 0,
        (Field::Object(e), Field::Object(a)) => equal_fields(e, a),
        (Field::List(e), Field::List(a)) => e.iter().zip(a).map(|(e, a)| equal_field(e, a)).sum(),
        (e, a) => usize::from(e == a),
    }
}

fn equal_fields(expected: &BTreeMap<String, Field>, actual: &BTreeMap<String, Field>) -> usize {
    expected
        .iter()
        .filter_map(|(key, e)| actual.get(key).map(|a| equal_field(e, a)))
        .sum()
}

fn subject(fields: &BTreeMap<String, Field>) -> Option<u64> {
    for name in ["guid", "caster", "attacker"] {
        if let Some(Field::Guid(guid)) = fields.get(name) {
            return Some(*guid);
        }
    }
    if let Some(Field::List(objects)) = fields.get("objects") {
        if let [Field::Object(object)] = objects.as_slice() {
            return subject(object);
        }
    }
    None
}

/// Where a creature fixture stands, if the Character holds another creature fixture of the same
/// entry. The entry alone then names two creatures, so the opening CREATE position decides.
fn duplicate_creature_position(fixtures: &[FixtureVerb], id: &str) -> Option<Position> {
    let creature = |fixture: &FixtureVerb| match fixture {
        FixtureVerb::Creature { id, entry, offset }
        | FixtureVerb::CreatureCorpse { id, entry, offset } => Some((id.clone(), *entry, *offset)),
        _ => None,
    };
    let (_, entry, offset) = fixtures
        .iter()
        .filter_map(creature)
        .find(|(own, _, _)| own == id)?;
    let shared = fixtures
        .iter()
        .filter_map(creature)
        .filter(|(_, other, _)| *other == entry)
        .count();
    let at = fixtures.iter().find_map(|fixture| match fixture {
        FixtureVerb::Character { at, .. } => Some(at),
        _ => None,
    })?;
    (shared > 1).then(|| at.offset(offset))
}

fn created_at(object: &BTreeMap<String, Field>, position: &Position) -> bool {
    let Some(Field::Object(movement)) = object.get("movement") else {
        return false;
    };
    let Some(Field::Object(created)) = movement.get("position") else {
        return false;
    };
    [("x", position.x), ("y", position.y), ("z", position.z)]
        .into_iter()
        .all(|(name, wanted)| {
            matches!(created.get(name), Some(Field::Float(value)) if (value - f64::from(wanted)).abs() < 0.1)
        })
}

fn opening_fixture_guid(
    trace: &TraceView,
    character: Option<&str>,
    entry: u32,
    position: Option<&Position>,
) -> Option<u64> {
    let mut matches = trace
        .packets
        .iter()
        .filter(|packet| {
            packet.checkpoint == "opening"
                && packet.character.as_deref() == character
                && packet.opcode == 169
        })
        .flat_map(|packet| match packet.fields.get("objects") {
            Some(Field::List(objects)) => objects.iter().collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .filter_map(|object| match object {
            Field::Object(object) => match (object.get("guid"), object.get("values")) {
                (Some(Field::Guid(guid)), Some(Field::Object(values)))
                    if values.get("field_3") == Some(&Field::Unsigned(u64::from(entry)))
                        && matches!(object.get("kind"), Some(Field::Unsigned(2 | 3)))
                        && position.map_or(true, |position| created_at(object, position)) =>
                {
                    Some(*guid)
                }
                _ => None,
            },
            _ => None,
        });
    let guid = matches.next()?;
    matches.next().is_none().then_some(guid)
}

/// The GUIDs a reply names at `field`. An object update names each updated object, so an update
/// in a gameobject use's checkpoint must touch only the used object.
fn named_fixtures<'a>(packet: &'a RecordedPacket, field: &str) -> Vec<Option<&'a Field>> {
    if packet.opcode != 0x00a9 {
        return vec![packet.fields.get(field)];
    }
    match packet.fields.get("objects") {
        Some(Field::List(objects)) => objects
            .iter()
            .map(|object| match object {
                Field::Object(object) => object.get(field),
                _ => None,
            })
            .collect(),
        _ => vec![None],
    }
}

fn opening_fixture_create(
    trace: &TraceView,
    recipient: &str,
    guid: u64,
) -> Option<BTreeMap<String, Field>> {
    let mut matches = trace
        .packets
        .iter()
        .filter(|packet| {
            packet.checkpoint == "opening"
                && packet.character.as_deref() == Some(recipient)
                && packet.opcode == 169
        })
        .filter_map(|packet| match packet.fields.get("objects") {
            Some(Field::List(objects)) => Some(objects),
            _ => None,
        })
        .flat_map(|objects| objects.iter())
        .filter_map(|object| match object {
            Field::Object(fields)
                if fields.get("guid") == Some(&Field::Guid(guid))
                    && matches!(fields.get("kind"), Some(Field::Unsigned(2 | 3)))
                    && matches!(fields.get("object_type"), Some(Field::Unsigned(_))) =>
            {
                Some(BTreeMap::from([
                    ("guid".into(), fields["guid"].clone()),
                    ("kind".into(), fields["kind"].clone()),
                    ("object_type".into(), fields["object_type"].clone()),
                ]))
            }
            _ => None,
        });
    let create = matches.next()?;
    matches.next().is_none().then_some(create)
}

impl Comparator<'_> {
    fn unmatched_opcode(&self, character: &Option<String>, opcode: u16) -> bool {
        self.unmatched_opcodes.iter().any(|(recipient, candidate)| {
            *candidate == opcode
                && character
                    .as_ref()
                    .map_or(true, |id| recipient.as_ref() == Some(id))
        })
    }

    fn unmatched_field(&self, character: &Option<String>, opcode: u16, path: &[String]) -> bool {
        self.unmatched_fields
            .iter()
            .any(|(recipient, candidate, candidate_path)| {
                *candidate == opcode
                    && candidate_path == path
                    && character
                        .as_ref()
                        .map_or(true, |id| recipient.as_ref() == Some(id))
            })
    }

    fn guid_matches(&self, expected: u64, actual: u64) -> bool {
        if expected == 0 || actual == 0 {
            expected == actual
        } else {
            expected >> 48 == actual >> 48
                && self
                    .expected_guids
                    .get(&expected)
                    .map_or(true, |mapped| *mapped == actual)
                && self
                    .actual_guids
                    .get(&actual)
                    .map_or(true, |mapped| *mapped == expected)
        }
    }

    fn packet_matches(&self, expected: &RecordedPacket, actual: &RecordedPacket) -> bool {
        expected.opcode == actual.opcode
            && match (subject(&expected.fields), subject(&actual.fields)) {
                (Some(e), Some(a)) => self.guid_matches(e, a),
                _ => true,
            }
    }

    fn difference(
        &mut self,
        location: &Location,
        rule: &str,
        reason: &str,
        expected: Option<&Field>,
        actual: Option<&Field>,
    ) {
        self.differences.push(Difference {
            classification: DifferenceClass::Rule,
            character: location.character.clone(),
            checkpoint: location.checkpoint.clone(),
            stream: location.stream.clone(),
            packet_index: location.packet_index,
            field_path: location.path.clone(),
            opcode: location.opcode,
            deviations: Vec::new(),
            rule: rule.into(),
            reason: reason.into(),
            expected: expected.cloned(),
            actual: actual.cloned(),
        });
    }

    fn guid_field(&mut self, location: &Location, expected: &Field, actual: &Field) {
        let (Field::Guid(e), Field::Guid(a)) = (expected, actual) else {
            unreachable!();
        };
        if !self.guid_matches(*e, *a) {
            self.difference(
                location,
                "guid_bijection",
                "GUID mapping must preserve type and be one-to-one; zero maps only to zero",
                Some(expected),
                Some(actual),
            );
        } else {
            self.expected_guids.insert(*e, *a);
            self.actual_guids.insert(*a, *e);
        }
    }

    fn fields(
        &mut self,
        opcode: u16,
        location: &Location,
        expected: &BTreeMap<String, Field>,
        actual: &BTreeMap<String, Field>,
    ) {
        for name in expected
            .keys()
            .chain(actual.keys())
            .collect::<BTreeSet<_>>()
        {
            let location = location.child(name.clone());
            match (expected.get(name), actual.get(name)) {
                (Some(e), Some(a)) => self.field(opcode, &location, e, a),
                (e, a) => {
                    self.difference(&location, "field_shape", "field is missing or extra", e, a)
                }
            }
        }
    }

    fn field(&mut self, opcode: u16, location: &Location, expected: &Field, actual: &Field) {
        if let Some((index, rule)) = self.rules.tolerances.iter().enumerate().find(|(_, rule)| {
            rule.opcode == opcode
                && rule.path == location.path
                && rule
                    .packet_index
                    .map_or(true, |index| location.packet_index == Some(index))
                && rule
                    .character
                    .as_ref()
                    .map_or(true, |id| location.character.as_ref() == Some(id))
        }) {
            self.used_tolerances.insert(index);
            if !rule.matches(expected, actual) {
                self.difference(
                    location,
                    &rule.name,
                    &rule.reason,
                    Some(expected),
                    Some(actual),
                );
            }
            return;
        }
        if let Some((index, rule)) = self.rules.data_fields.iter().enumerate().find(|(_, rule)| {
            rule.opcode == opcode
                && rule.path == location.path
                && rule
                    .character
                    .as_ref()
                    .map_or(true, |id| location.character.as_ref() == Some(id))
        }) {
            self.used_data_fields.insert(index);
            let valid_shape = data_shape_matches(expected, actual);
            if !valid_shape || expected != actual {
                self.difference(
                    location,
                    &rule.name,
                    &rule.reason,
                    Some(expected),
                    Some(actual),
                );
                if valid_shape {
                    self.differences.last_mut().unwrap().classification = DifferenceClass::Data;
                }
            }
            return;
        }
        if let Some((index, rule)) = self.rules.random.iter().enumerate().find(|(_, r)| {
            r.opcode == opcode
                && r.path == location.path
                && r.character
                    .as_ref()
                    .map_or(true, |id| location.character.as_ref() == Some(id))
        }) {
            self.used_random.insert(index);
            self.random_values
                .push((index, location.clone(), expected.clone(), actual.clone()));
            if !rule.range.contains(expected) || !rule.range.contains(actual) {
                self.difference(
                    location,
                    &rule.name,
                    &rule.reason,
                    Some(expected),
                    Some(actual),
                );
            }
            return;
        }
        if let Some((index, rule)) = self.rules.identities.iter().enumerate().find(|(_, rule)| {
            rule.opcode == opcode
                && rule.path == location.path
                && rule
                    .character
                    .as_ref()
                    .map_or(true, |id| location.character.as_ref() == Some(id))
                && (!rule.is_unit_link()
                    || matches!((expected, actual), (Field::Guid(_), Field::Guid(_))))
        }) {
            self.used_identities.insert(index);
            if rule.guid_high_path().is_some()
                && matches!((expected, actual), (Field::Guid(_), Field::Guid(_)))
            {
                self.guid_field(location, expected, actual);
                return;
            }
            let matches = match (expected, actual) {
                (Field::Unsigned(e), Field::Unsigned(a))
                    if u32::try_from(*e).is_ok() && u32::try_from(*a).is_ok() =>
                {
                    !self
                        .identities
                        .get(&(index, location.character.clone(), *e))
                        .is_some_and(|mapped| mapped != a)
                        && !self
                            .reverse_identities
                            .get(&(index, location.character.clone(), *a))
                            .is_some_and(|mapped| mapped != e)
                }
                _ => false,
            };
            if matches {
                if let (Field::Unsigned(e), Field::Unsigned(a)) = (expected, actual) {
                    self.identities
                        .insert((index, location.character.clone(), *e), *a);
                    self.reverse_identities
                        .insert((index, location.character.clone(), *a), *e);
                }
            } else {
                self.difference(
                    location,
                    &rule.name,
                    &rule.reason,
                    Some(expected),
                    Some(actual),
                );
            }
            return;
        }
        if let Some((index, rule)) = self.rules.clocks.iter().enumerate().find(|(_, rule)| {
            rule.opcode == opcode
                && rule.path == location.path
                && rule
                    .character
                    .as_ref()
                    .map_or(true, |id| location.character.as_ref() == Some(id))
        }) {
            self.used_clocks.insert(index);
            let matches = if let (Field::Unsigned(e), Field::Unsigned(a)) = (expected, actual) {
                match (u32::try_from(*e), u32::try_from(*a)) {
                    (Ok(e), Ok(a)) => {
                        let (eo, ao) = *self
                            .clock_origins
                            .entry((index, location.character.clone()))
                            .or_insert((e, a));
                        u64::from(e.wrapping_sub(eo).abs_diff(a.wrapping_sub(ao)))
                            <= rule.tolerance_ms
                    }
                    _ => false,
                }
            } else {
                false
            };
            if !matches {
                self.difference(
                    location,
                    &rule.name,
                    &rule.reason,
                    Some(expected),
                    Some(actual),
                );
            }
            return;
        }
        match (expected, actual) {
            (Field::Guid(_), Field::Guid(_)) => {
                self.guid_field(location, expected, actual);
            }
            (Field::TimeMs(e), Field::TimeMs(a)) => {
                if e.abs_diff(*a) > self.rules.time_tolerance_ms {
                    self.difference(
                        location,
                        "time_tolerance",
                        "time exceeds the configured millisecond tolerance",
                        Some(expected),
                        Some(actual),
                    );
                }
            }
            (Field::WallClockMs(e), Field::WallClockMs(a)) => {
                if e.abs_diff(self.recorded_at.0) > self.rules.wall_clock_tolerance_ms
                    || a.abs_diff(self.recorded_at.1) > self.rules.wall_clock_tolerance_ms
                {
                    self.difference(
                        location,
                        "wall_clock",
                        "wall clock must be near its own recording time",
                        Some(expected),
                        Some(actual),
                    );
                }
            }
            (Field::List(e), Field::List(a)) => {
                let keyed = e.iter().chain(a).any(
                    |field| matches!(field, Field::Object(fields) if subject(fields).is_some()),
                );
                let pairs = if e.len() == a.len() && !keyed {
                    (0..e.len()).map(|i| (Some(i), Some(i))).collect()
                } else {
                    align(e.len(), a.len(), |i, j| {
                        let matches = match (&e[i], &a[j]) {
                            (Field::Object(e), Field::Object(a)) => {
                                match (subject(e), subject(a)) {
                                    (Some(e), Some(a)) => self.guid_matches(e, a),
                                    _ => e == a,
                                }
                            }
                            (e, a) => e == a,
                        };
                        matches.then_some(usize::from(e[i] == a[j]))
                    })
                };
                for (ei, ai) in pairs {
                    let location = location.child(ei.or(ai).unwrap().to_string());
                    match (ei, ai) {
                        (Some(i), Some(j)) => self.field(opcode, &location, &e[i], &a[j]),
                        _ => self.difference(
                            &location,
                            "list_shape",
                            "list item is missing or extra",
                            ei.map(|i| &e[i]),
                            ai.map(|i| &a[i]),
                        ),
                    }
                }
            }
            (Field::Object(e), Field::Object(a)) => self.fields(opcode, location, e, a),
            _ if expected == actual => (),
            _ => self.difference(
                location,
                "exact_field",
                "field type and value must match",
                Some(expected),
                Some(actual),
            ),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliberateDeviation {
    pub name: String,
    pub reason: String,
    pub source: String,
    pub difference: DeviationKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviationKind {
    FieldValue {
        checkpoint: String,
        opcode: u16,
        path: Vec<String>,
        expected: Field,
        actual: Field,
    },
    UnexpectedPacket {
        checkpoint: String,
        opcode: u16,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppliedDeviation {
    pub name: String,
    pub reason: String,
    pub source: String,
}

impl DeliberateDeviation {
    fn applies(&self, difference: &Difference) -> bool {
        if difference.classification != DifferenceClass::Rule {
            return false;
        }
        match &self.difference {
            DeviationKind::FieldValue {
                checkpoint,
                opcode,
                path,
                expected,
                actual,
            } => {
                difference.checkpoint == *checkpoint
                    && difference.opcode == Some(*opcode)
                    && difference.field_path == *path
                    && !path.is_empty()
                    && difference.expected.as_ref() == Some(expected)
                    && difference.actual.as_ref() == Some(actual)
            }
            DeviationKind::UnexpectedPacket { checkpoint, opcode } => {
                difference.rule == "unexpected_packet"
                    && difference.checkpoint == *checkpoint
                    && difference.opcode == Some(*opcode)
                    && difference.actual.is_some()
            }
        }
    }
}

fn contains_guid(field: &Field, guid: u64) -> bool {
    match field {
        Field::Guid(value) => *value == guid,
        Field::List(values) => values.iter().any(|field| contains_guid(field, guid)),
        Field::Object(values) => values.values().any(|field| contains_guid(field, guid)),
        _ => false,
    }
}

/// A boat or zeppelin (HIGHGUID_MO_TRANSPORT).
pub(crate) fn is_transport(guid: u64) -> bool {
    guid >> 48 == 0x1fc0
}

/// vmangos announces boats and zeppelins to every player on their map whenever they arrive or
/// leave, on the world's clock and whatever the scenario does. So an object update loses its
/// transport blocks and the transport GUIDs of its out-of-range lists, on both sides and in every
/// checkpoint and stream. Returns false when nothing else is left, so the packet is dropped. A packet
/// that lost a transport no longer carries one, so its `has_transport` flag becomes 0; a packet that
/// had none keeps its own flag.
pub(crate) fn strip_transports(packet: &mut RecordedPacket) -> bool {
    if packet.opcode != 0x00a9 {
        return true;
    }
    let Some(Field::List(objects)) = packet.fields.get_mut("objects") else {
        return true;
    };
    if objects.is_empty() {
        return true;
    }
    let mut removed = false;
    objects.retain_mut(|object| {
        let Field::Object(fields) = object else {
            return true;
        };
        if let Some(Field::Guid(guid)) = fields.get("guid") {
            removed |= is_transport(*guid);
            return !is_transport(*guid);
        }
        let Some(Field::List(guids)) = fields.get_mut("guids") else {
            return true;
        };
        if guids.is_empty() {
            return true;
        }
        let before = guids.len();
        guids.retain(|guid| !matches!(guid, Field::Guid(guid) if is_transport(*guid)));
        removed |= guids.len() != before;
        !guids.is_empty()
    });
    if objects.is_empty() {
        return false;
    }
    if removed {
        if let Some(flag) = packet.fields.get_mut("has_transport") {
            *flag = Field::Unsigned(0);
        }
    }
    true
}

fn without_transports(trace: &Trace) -> Trace {
    let mut trace = trace.clone();
    trace.packets.retain_mut(strip_transports);
    trace
}

pub(crate) fn scoped_trace(
    scenario: &Scenario,
    trace: &Trace,
    rules: &EquivalenceRules,
) -> Result<Trace> {
    let trace = without_transports(trace);
    let scoped = character_scoped(scenario, &TraceView::of(&trace), rules)?;
    Ok(scoped.unwrap_or(trace))
}

/// The trace as a Character scope compares it, or None when the rules have no scope and the trace
/// is compared as it is. Each packet is scoped on its own, from the header and itself.
fn character_scoped(
    scenario: &Scenario,
    trace: &TraceView,
    rules: &EquivalenceRules,
) -> Result<Option<Trace>> {
    let Some(scope) = &rules.character_scope else {
        return Ok(None);
    };
    ensure!(
        trace.header.character_guid != 0 || !trace.header.characters.is_empty(),
        "Character-scoped rules require the recorded Character GUID"
    );
    let mut result = Vec::with_capacity(trace.packets.len());
    for packet in &trace.packets {
        scope_packet(scenario, trace.header, scope, rules, packet, &mut result);
    }
    Ok(Some(Trace {
        header: trace.header.clone(),
        packets: result,
        roll_check: trace.roll_check.clone(),
        spell_roll_check: trace.spell_roll_check.clone(),
    }))
}

/// A trace whose packets are borrowed, so a comparison reads a prepared golden's packets and a
/// candidate's changed packets where they are.
#[derive(PartialEq)]
pub(crate) struct TraceView<'a> {
    header: &'a Header,
    packets: Vec<&'a RecordedPacket>,
    roll_check: &'a Option<crate::rolls::CheckRecording>,
    spell_roll_check: &'a Option<crate::spell_rolls::CheckRecording>,
}

impl<'a> TraceView<'a> {
    fn of(trace: &'a Trace) -> Self {
        Self::with(trace, trace.packets.iter().collect())
    }

    fn with(trace: &'a Trace, packets: Vec<&'a RecordedPacket>) -> Self {
        Self {
            header: &trace.header,
            packets,
            roll_check: &trace.roll_check,
            spell_roll_check: &trace.spell_roll_check,
        }
    }
}

/// How many packets a candidate keeps from the start of the golden, and then from its end. Equal
/// candidates give equal counts, and the packets between them differ from the golden's.
pub(crate) fn kept_packets(
    golden: &[RecordedPacket],
    candidate: &[RecordedPacket],
) -> (usize, usize) {
    let prefix = golden
        .iter()
        .zip(candidate)
        .take_while(|(golden, candidate)| golden == candidate)
        .count();
    let suffix = golden[prefix..]
        .iter()
        .rev()
        .zip(candidate[prefix..].iter().rev())
        .take_while(|(golden, candidate)| golden == candidate)
        .count();
    (prefix, suffix)
}

/// A Golden Trace prepared for comparison with many candidates that each change a few of its
/// packets, as the strictness analyzer makes them. Stripping transports and scoping work packet
/// by packet, so a candidate borrows the golden's prepared packets wherever it keeps them and
/// prepares only the ones it changes. Comparisons are those of `compare`.
pub(crate) struct PreparedGolden<'a> {
    golden: &'a GoldenTrace,
    /// Each golden packet without its transports, or None when nothing else is left.
    stripped: Vec<Option<RecordedPacket>>,
    /// What the Character scope compares of each golden packet; empty without a scope.
    scoped: Vec<Vec<RecordedPacket>>,
}

/// The packets a candidate changes, prepared as the golden's are.
pub(crate) struct PreparedCandidate<'c> {
    candidate: &'c Trace,
    prefix: usize,
    suffix: usize,
    stripped: Vec<RecordedPacket>,
    scoped: Vec<RecordedPacket>,
}

impl<'a> PreparedGolden<'a> {
    pub(crate) fn new(golden: &'a GoldenTrace) -> Result<Self> {
        let trace = golden.trace();
        let stripped: Vec<_> = trace
            .packets
            .iter()
            .map(|packet| {
                let mut packet = packet.clone();
                strip_transports(&mut packet).then_some(packet)
            })
            .collect();
        let mut prepared = Self {
            golden,
            scoped: Vec::new(),
            stripped,
        };
        prepared.scoped = prepared
            .stripped
            .iter()
            .map(|packet| prepared.scope(&trace.header, packet.iter()))
            .collect::<Result<_>>()?;
        Ok(prepared)
    }

    fn scope<'p>(
        &self,
        header: &Header,
        packets: impl Iterator<Item = &'p RecordedPacket>,
    ) -> Result<Vec<RecordedPacket>> {
        let scenario = self.golden.scenario();
        let mut result = Vec::new();
        if let Some(scope) = &scenario.rules.character_scope {
            ensure!(
                header.character_guid != 0 || !header.characters.is_empty(),
                "Character-scoped rules require the recorded Character GUID"
            );
            for packet in packets {
                scope_packet(
                    scenario,
                    header,
                    scope,
                    &scenario.rules,
                    packet,
                    &mut result,
                );
            }
        }
        Ok(result)
    }

    /// The golden itself, as a candidate that changes nothing.
    fn unchanged(&self) -> PreparedCandidate<'a> {
        PreparedCandidate {
            candidate: self.golden.trace(),
            prefix: self.stripped.len(),
            suffix: 0,
            stripped: Vec::new(),
            scoped: Vec::new(),
        }
    }

    /// The packets the candidate changes, stripped and scoped. The candidate must have the
    /// golden's header, as every strictness mutation does.
    fn prepare<'c>(&self, candidate: &'c Trace) -> Result<PreparedCandidate<'c>> {
        let golden = self.golden.trace();
        ensure!(
            candidate.header == golden.header,
            "a prepared comparison needs the golden's header"
        );
        let (prefix, suffix) = kept_packets(&golden.packets, &candidate.packets);
        let stripped: Vec<_> = candidate.packets[prefix..candidate.packets.len() - suffix]
            .iter()
            .filter_map(|packet| {
                let mut packet = packet.clone();
                strip_transports(&mut packet).then_some(packet)
            })
            .collect();
        let scoped = self.scope(&candidate.header, stripped.iter())?;
        Ok(PreparedCandidate {
            candidate,
            prefix,
            suffix,
            stripped,
            scoped,
        })
    }

    /// The candidate without its transports, and then after the Character scope when there is
    /// one: what `without_transports` and `character_scoped` make of it.
    fn views<'v>(
        &'v self,
        candidate: &'v PreparedCandidate,
    ) -> (TraceView<'v>, Option<TraceView<'v>>) {
        let tail = self.stripped.len() - candidate.suffix..self.stripped.len();
        let stripped = TraceView::with(
            candidate.candidate,
            self.stripped[..candidate.prefix]
                .iter()
                .flatten()
                .chain(&candidate.stripped)
                .chain(self.stripped[tail.clone()].iter().flatten())
                .collect(),
        );
        let scoped = self
            .golden
            .scenario()
            .rules
            .character_scope
            .as_ref()
            .map(|_| {
                TraceView::with(
                    candidate.candidate,
                    self.scoped[..candidate.prefix]
                        .iter()
                        .flatten()
                        .chain(&candidate.scoped)
                        .chain(self.scoped[tail].iter().flatten())
                        .collect(),
                )
            });
        (stripped, scoped)
    }

    /// Whether the Character scope leaves the candidate as it leaves the golden.
    pub(crate) fn same_when_scoped(&self, candidate: &Trace) -> Result<bool> {
        let golden = self.unchanged();
        let golden = self.views(&golden);
        let candidate = self.prepare(candidate)?;
        let candidate = self.views(&candidate);
        Ok(candidate.1.as_ref().unwrap_or(&candidate.0) == golden.1.as_ref().unwrap_or(&golden.0))
    }

    /// `compare` of the golden with a candidate, with no Deliberate Deviations.
    pub(crate) fn compare(&self, candidate: &Trace) -> Result<Comparison> {
        candidate.validate()?;
        let golden = self.unchanged();
        let (expected, expected_scoped) = self.views(&golden);
        let candidate = self.prepare(candidate)?;
        let (actual, actual_scoped) = self.views(&candidate);
        compare_traces(
            self.golden.scenario(),
            &self.golden.scenario().rules,
            &expected,
            &actual,
            Some((
                expected_scoped.as_ref().unwrap_or(&expected),
                actual_scoped.as_ref().unwrap_or(&actual),
            )),
            &[],
        )
    }
}

/// Appends what a Character scope compares of one packet. A packet is scoped from the header and
/// itself alone, so a trace scopes packet by packet.
fn scope_packet(
    scenario: &Scenario,
    header: &Header,
    scope: &CharacterScope,
    rules: &EquivalenceRules,
    packet: &RecordedPacket,
    result: &mut Vec<RecordedPacket>,
) {
    let character_guid = packet
        .character
        .as_ref()
        .and_then(|id| header.characters.get(id))
        .copied()
        .unwrap_or(header.character_guid);
    let in_scope = |guid: u64| {
        scope.all_objects
            || guid == character_guid
            || (scope.all_characters && header.characters.values().any(|value| *value == guid))
    };
    let exclude_self = scope.creates_only
        || packet
            .character
            .as_ref()
            .is_some_and(|id| scope.exclude_self_for.contains(id));
    let declared_stream = scenario
        .steps
        .iter()
        .find(|step| step.id == packet.checkpoint)
        .map(|step| {
            step.checkpoint
                .for_character(packet.character.as_deref().unwrap_or(""))
                .map_or_else(
                    || step.checkpoint.stream(&step.id, packet.opcode),
                    |capture| capture.stream(&step.id, packet.opcode),
                )
        });
    if packet.stream == Stream::Opening
        || packet.stream == Stream::Unexpected
        || packet.stream == Stream::Malformed
        || declared_stream.as_ref() != Some(&packet.stream)
    {
        result.push(packet.clone());
        return;
    }
    if let Some(subjects) = scope
        .packets
        .iter()
        .find(|subjects| subjects.opcode == packet.opcode)
    {
        let fields: Vec<_> = subjects
            .paths
            .iter()
            .filter_map(|path| field_at(&packet.fields, path))
            .collect();
        if !fields.is_empty()
            && !fields.iter().any(|field| {
                header
                    .characters
                    .values()
                    .any(|guid| scope.all_characters && contains_guid(field, *guid))
                    || contains_guid(field, character_guid)
            })
        {
            return;
        }
    }
    if packet.opcode == 0x00a9 {
        if let Some(Field::List(objects)) = packet.fields.get("objects") {
            for object in objects {
                let mut object = object.clone();
                if let Field::Object(fields) = &mut object {
                    if let Some(Field::Guid(guid)) = fields.get("guid") {
                        if !in_scope(*guid) || (exclude_self && *guid == character_guid) {
                            continue;
                        }
                    } else if let Some(Field::List(guids)) = fields.get_mut("guids") {
                        guids.retain(
                            |guid| !matches!(guid, Field::Guid(value) if !in_scope(*value)),
                        );
                        if guids.is_empty() {
                            continue;
                        }
                    }
                    if scope.creates_only
                        && !matches!(fields.get("kind"), Some(Field::Unsigned(2 | 3)))
                    {
                        continue;
                    }
                    if matches!(fields.get("kind"), Some(Field::Unsigned(2 | 3))) {
                        if let Some(Field::Object(values)) = fields.get_mut("values") {
                            values.retain(|name, _| {
                                !scope
                                    .exclude_create_values
                                    .iter()
                                    .any(|rule| rule.contains(packet.character.as_deref(), name))
                            });
                        }
                    }
                    // Players, creatures and pets.
                    let unit = matches!(
                        fields.get("guid"),
                        Some(Field::Guid(guid)) if matches!(guid >> 48, 0 | 0xf130 | 0xf140)
                    );
                    if let Some(Field::Object(values)) = fields.get_mut("values") {
                        for rule in &rules.identities {
                            if rule
                                .character
                                .as_ref()
                                .is_some_and(|id| packet.character.as_ref() != Some(id))
                            {
                                continue;
                            }
                            let Some(high_path) = rule.guid_high_path() else {
                                continue;
                            };
                            if rule.is_unit_link() && !unit {
                                continue;
                            }
                            let low = &rule.path[3];
                            let high = &high_path[3];
                            if let (Some(Field::Unsigned(lo)), Some(Field::Unsigned(hi))) =
                                (values.get(low), values.get(high))
                            {
                                if let (Ok(lo), Ok(hi)) = (u32::try_from(*lo), u32::try_from(*hi)) {
                                    let guid = Field::Guid(u64::from(lo) | (u64::from(hi) << 32));
                                    values.insert(low.clone(), guid.clone());
                                    values.insert(high.clone(), guid);
                                }
                            }
                        }
                    }
                    if fields.get("kind") == Some(&Field::Unsigned(0)) {
                        if let Some(Field::Object(values)) = fields.get("values") {
                            if !values.is_empty() {
                                for (name, value) in values {
                                    let mut single = fields.clone();
                                    single.insert(
                                        "values".into(),
                                        Field::Object(BTreeMap::from([(
                                            name.clone(),
                                            value.clone(),
                                        )])),
                                    );
                                    result.push(object_packet(packet, Field::Object(single)));
                                }
                                continue;
                            }
                        }
                    }
                }
                result.push(object_packet(packet, object));
            }
            return;
        }
    }
    result.push(packet.clone());
}

fn object_packet(packet: &RecordedPacket, object: Field) -> RecordedPacket {
    let mut packet = packet.clone();
    packet
        .fields
        .insert("objects".into(), Field::List(vec![object]));
    packet
}

pub(crate) fn update_field(packet: &RecordedPacket) -> Option<String> {
    if packet.opcode != 0x00a9 {
        return None;
    }
    let Field::List(objects) = packet.fields.get("objects")? else {
        return None;
    };
    let [Field::Object(object)] = objects.as_slice() else {
        return None;
    };
    if object.get("kind") != Some(&Field::Unsigned(0)) {
        return None;
    }
    let Field::Object(values) = object.get("values")? else {
        return None;
    };
    (values.len() == 1).then(|| values.keys().next().unwrap().clone())
}

fn field_at<'a>(fields: &'a BTreeMap<String, Field>, path: &[String]) -> Option<&'a Field> {
    let (first, rest) = path.split_first()?;
    let mut value = fields.get(first)?;
    for part in rest {
        value = match value {
            Field::Object(fields) => fields.get(part)?,
            Field::List(items) => items.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
}

fn received_create(trace: &TraceView, recipient: &str, checkpoint: &str, target_guid: u64) -> bool {
    trace.packets.iter().any(|packet| {
        packet.character.as_deref() == Some(recipient)
            && packet.checkpoint == checkpoint
            && packet.opcode == 0x00a9
            && matches!(packet.stream, Stream::Broadcast(_))
            && matches!(packet.fields.get("objects"), Some(Field::List(objects)) if objects.iter().any(|object| {
                matches!(object, Field::Object(fields)
                    if matches!(fields.get("kind"), Some(Field::Unsigned(2 | 3)))
                        && fields.get("guid") == Some(&Field::Guid(target_guid)))
            }))
    })
}

impl PacketTimingRule {
    fn applies(&self, packet: &RecordedPacket) -> bool {
        self.opcode == packet.opcode
            && self
                .character
                .as_ref()
                .map_or(true, |id| packet.character.as_ref() == Some(id))
            && (self.path.is_empty() || field_at(&packet.fields, &self.path).is_some())
            && (!self.values_only
                || field_at(
                    &packet.fields,
                    &[self.path[0].clone(), self.path[1].clone(), "kind".into()],
                ) == Some(&Field::Unsigned(0)))
            && (!self.creates_only
                || matches!(
                    field_at(&packet.fields, &self.path),
                    Some(Field::Unsigned(2 | 3))
                ))
    }
}

pub(crate) fn validate_rule_samples(scenario: &Scenario, trace: &Trace) -> Result<()> {
    let trace = scoped_trace(scenario, trace, &scenario.rules)?;
    for (name, reason, character, opcode, path, unchecked) in scenario
        .rules
        .identities
        .iter()
        .map(|rule| {
            (
                &rule.name,
                &rule.reason,
                &rule.character,
                rule.opcode,
                &rule.path,
                "identity consistency is unchecked: single sample",
            )
        })
        .chain(scenario.rules.clocks.iter().map(|rule| {
            (
                &rule.name,
                &rule.reason,
                &rule.character,
                rule.opcode,
                &rule.path,
                "clock consistency is unchecked: single sample",
            )
        }))
    {
        let recipients: Vec<_> = if scenario.schema_version == 4 {
            scenario.characters.iter().map(|c| Some(&c.id)).collect()
        } else {
            vec![None]
        };
        for recipient in recipients {
            if character.as_ref().is_some_and(|id| Some(id) != recipient) {
                continue;
            }
            let samples = trace
                .packets
                .iter()
                .filter(|packet| {
                    packet.opcode == opcode
                        && recipient.map_or(true, |id| packet.character.as_ref() == Some(id))
                        && scenario.steps.iter().any(|step| {
                            step.id == packet.checkpoint
                                && step
                                    .checkpoint
                                    .for_character(packet.character.as_deref().unwrap_or(""))
                                    .map_or_else(
                                        || step.checkpoint.stream(&step.id, opcode),
                                        |capture| capture.stream(&step.id, opcode),
                                    )
                                    == packet.stream
                                && !matches!(
                                    packet.stream,
                                    Stream::Opening | Stream::Unexpected | Stream::Malformed
                                )
                        })
                        && field_at(&packet.fields, path).is_some()
                })
                .take(2)
                .count();
            ensure!(
                samples != 1 || reason.to_ascii_lowercase().contains(unchecked),
                "rule {name} has one sample for Character {}; its reason must state '{unchecked}'",
                recipient.map_or("single", String::as_str)
            );
        }
    }
    Ok(())
}

/// Checkpoint, recipient, stream, split VALUES field and the Character that field belongs to.
type StreamKey = (
    String,
    Option<String>,
    Stream,
    Option<String>,
    Option<String>,
);
type Streams<'a> = BTreeMap<StreamKey, Vec<&'a RecordedPacket>>;

impl Comparator<'_> {
    fn packets<'a>(
        &mut self,
        scenario: &Scenario,
        trace: &TraceView<'a>,
        expected: bool,
        check_replies: bool,
    ) -> Streams<'a> {
        let mut streams = BTreeMap::new();
        for (index, packet) in trace.packets.iter().copied().enumerate() {
            if packet.stream == Stream::Opening {
                if packet.checkpoint != "opening" {
                    let allowed = scenario.steps.iter().any(|step| {
                        step.id == packet.checkpoint
                            && ((step.character == packet.character
                                && matches!(
                                    step.action.as_ref(),
                                    Some(SessionAction::Connect | SessionAction::Reconnect)
                                ))
                                || step.events.iter().any(|event| {
                                    packet.character.as_deref() == Some(event.character.as_str())
                                        && matches!(
                                            event.action,
                                            SessionAction::Connect | SessionAction::Reconnect
                                        )
                                }))
                            && step
                                .checkpoint
                                .for_character(packet.character.as_deref().unwrap_or(""))
                                .is_some_and(|capture| {
                                    capture.stream(&step.id, packet.opcode) == Stream::Unexpected
                                })
                    });
                    if !allowed {
                        self.difference(
                            &Location {
                                character: packet.character.clone(),
                                checkpoint: packet.checkpoint.clone(),
                                stream: Some(Stream::Opening),
                                packet_index: Some(index),
                                path: Vec::new(),
                                opcode: Some(packet.opcode),
                            },
                            "unexpected_opening",
                            "only undeclared packets during a Character connection can be opening packets",
                            None,
                            Some(&Field::Unsigned(packet.opcode.into())),
                        );
                    }
                }
                continue;
            }
            let location = Location {
                character: packet.character.clone(),
                checkpoint: packet.checkpoint.clone(),
                stream: Some(packet.stream.clone()),
                packet_index: Some(index),
                path: Vec::new(),
                opcode: Some(packet.opcode),
            };
            let value = Field::Unsigned(packet.opcode.into());
            let (e, a) = if expected {
                (Some(&value), None)
            } else {
                (None, Some(&value))
            };
            let Some(step) = scenario.steps.iter().find(|s| s.id == packet.checkpoint) else {
                self.difference(
                    &location,
                    "unexpected_checkpoint",
                    "checkpoint is absent from the scenario",
                    e,
                    a,
                );
                continue;
            };
            let stream = step
                .checkpoint
                .for_character(packet.character.as_deref().unwrap_or(""))
                .map_or_else(
                    || step.checkpoint.stream(&step.id, packet.opcode),
                    |capture| capture.stream(&step.id, packet.opcode),
                );
            if stream == Stream::Unexpected {
                let rule = self
                    .rules
                    .unexpected_packets
                    .iter()
                    .filter(|r| {
                        r.checkpoint == packet.checkpoint
                            && r.opcode == packet.opcode
                            && r.character
                                .as_ref()
                                .map_or(true, |id| packet.character.as_ref() == Some(id))
                    })
                    .max_by_key(|rule| rule.character.is_some());
                if packet.stream == Stream::Malformed {
                    self.difference(
                        &location,
                        "packet_decode",
                        "packet could not be decoded",
                        e,
                        a,
                    );
                } else if !rule.is_some_and(|rule| {
                    rule.subject_guid_high.map_or(true, |high| {
                        subject(&packet.fields).is_some_and(|guid| guid >> 48 == u64::from(high))
                    })
                }) {
                    self.difference(
                        &location,
                        "unexpected_packet",
                        "opcode is undeclared in this checkpoint",
                        e,
                        a,
                    );
                }
                continue;
            }
            if packet.stream == Stream::Malformed {
                self.difference(
                    &location,
                    "packet_decode",
                    "declared packet could not be decoded",
                    e,
                    a,
                );
            } else if packet.stream != stream {
                self.difference(
                    &location,
                    "packet_stream",
                    "packet stream does not match its scenario declaration",
                    e,
                    a,
                );
            }
            if packet.opcode == 0x02f4
                && packet.fields.get("weather_type") == Some(&Field::Unsigned(0))
            {
                for (name, required) in
                    [("grade", Field::Float(0.0)), ("sound", Field::Unsigned(0))]
                {
                    if packet.fields.get(name) != Some(&required) {
                        self.difference(
                            &location.child(name.into()),
                            "clear_weather",
                            "weather type 0 requires grade and sound 0",
                            Some(&required),
                            packet.fields.get(name),
                        );
                    }
                }
            }
            let scope = self.rules.character_scope.as_ref();
            let field = scope.and_then(|_| update_field(packet));
            let owner = scope
                .filter(|scope| scope.unordered_characters && field.is_some())
                .and_then(|_| subject(&packet.fields))
                .and_then(|guid| {
                    let mut characters = trace.header.characters.iter();
                    characters.find(|(_, value)| **value == guid)
                })
                .map(|(id, _)| id.clone());
            streams
                .entry((
                    packet.checkpoint.clone(),
                    packet.character.clone(),
                    stream,
                    field,
                    owner,
                ))
                .or_insert_with(Vec::new)
                .push(packet);
        }
        if check_replies {
            for step in &scenario.steps {
                let captures: Vec<_> = if scenario.schema_version == 4 {
                    step.checkpoint
                        .characters
                        .iter()
                        .map(|capture| {
                            (
                                Some(capture.character.as_str()),
                                capture.replies.as_slice(),
                                capture.expect.as_slice(),
                            )
                        })
                        .collect()
                } else {
                    vec![(
                        None,
                        step.checkpoint.replies.as_slice(),
                        step.checkpoint.expect.as_slice(),
                    )]
                };
                for (character, replies, assertions) in captures {
                    if let Some(capture) =
                        character.and_then(|id| step.checkpoint.for_character(id))
                    {
                        for target in &capture.creates {
                            let target_guid = trace.header.characters[target];
                            if !received_create(trace, character.unwrap(), &step.id, target_guid) {
                                self.difference(
                                    &Location {
                                        character: character.map(str::to_owned),
                                        checkpoint: step.id.clone(),
                                        stream: Some(Stream::Broadcast("objects".into())),
                                        packet_index: None,
                                        path: vec!["objects".into()],
                                        opcode: Some(0x00a9),
                                    },
                                    "checkpoint_create",
                                    "Character must receive the named Character's CREATE update",
                                    Some(&Field::Guid(target_guid)),
                                    None,
                                );
                            }
                        }
                    }
                    let received: Vec<_> = trace
                        .packets
                        .iter()
                        .filter(|packet| {
                            packet.checkpoint == step.id
                                && packet.character.as_deref() == character
                                && replies.contains(&packet.opcode)
                        })
                        .map(|packet| packet.opcode)
                        .collect();
                    for assertion in assertions {
                        let count = trace
                            .packets
                            .iter()
                            .filter(|packet| {
                                packet.checkpoint == step.id
                                    && packet.character.as_deref() == character
                                    && packet.opcode == assertion.opcode
                                    && field_at(&packet.fields, &assertion.path)
                                        == Some(&assertion.value)
                                    && (!assertion.values_only
                                        || field_at(
                                            &packet.fields,
                                            &[
                                                "objects".into(),
                                                assertion.path[1].clone(),
                                                "kind".into(),
                                            ],
                                        ) == Some(&Field::Unsigned(0)))
                            })
                            .count();
                        if count != assertion.count {
                            self.difference(
                                &Location {
                                    character: character.map(str::to_owned),
                                    checkpoint: step.id.clone(),
                                    stream: None,
                                    packet_index: None,
                                    path: assertion.path.clone(),
                                    opcode: Some(assertion.opcode),
                                },
                                "checkpoint_assertion",
                                "matching field occurrences must meet the scenario assertion",
                                Some(&Field::Unsigned(assertion.count as u64)),
                                Some(&Field::Unsigned(count as u64)),
                            );
                        }
                    }
                    if received != replies {
                        let location = Location {
                            character: character.map(str::to_owned),
                            checkpoint: step.id.clone(),
                            stream: Some(Stream::Reply(step.id.clone())),
                            packet_index: None,
                            path: Vec::new(),
                            opcode: None,
                        };
                        let opcodes = |opcodes: &[u16]| {
                            Field::List(
                                opcodes
                                    .iter()
                                    .map(|v| Field::Unsigned((*v).into()))
                                    .collect(),
                            )
                        };
                        self.difference(
                            &location,
                            "checkpoint_replies",
                            "reply opcodes must match the scenario in order and multiplicity",
                            Some(&opcodes(replies)),
                            Some(&opcodes(&received)),
                        );
                    }
                }
            }
        }
        streams
    }

    fn finish(mut self, deviations: &[DeliberateDeviation]) -> Result<Comparison> {
        let mut names = BTreeSet::new();
        for deviation in deviations {
            ensure!(
                identifier(&deviation.name) && names.insert(&deviation.name),
                "invalid or duplicate deviation name"
            );
            ensure!(
                !deviation.reason.trim().is_empty() && !deviation.source.trim().is_empty(),
                "deviation needs a reason and source"
            );
            let mut used = false;
            for difference in &mut self.differences {
                if deviation.applies(difference) {
                    used = true;
                    difference.deviations.push(AppliedDeviation {
                        name: deviation.name.clone(),
                        reason: deviation.reason.clone(),
                        source: deviation.source.clone(),
                    });
                }
            }
            if !used {
                self.difference(
                    &Location {
                        character: None,
                        checkpoint: String::new(),
                        stream: None,
                        packet_index: None,
                        path: Vec::new(),
                        opcode: None,
                    },
                    "unused_deviation",
                    &format!("{}: {}", deviation.name, deviation.reason),
                    None,
                    None,
                );
            }
        }
        Ok(Comparison {
            differences: self.differences,
        })
    }
}

fn comparator(rules: &EquivalenceRules, recorded_at: (u64, u64)) -> Comparator<'_> {
    Comparator {
        rules,
        recorded_at,
        expected_guids: BTreeMap::new(),
        actual_guids: BTreeMap::new(),
        used_random: BTreeSet::new(),
        random_values: Vec::new(),
        identities: BTreeMap::new(),
        reverse_identities: BTreeMap::new(),
        used_identities: BTreeSet::new(),
        clock_origins: BTreeMap::new(),
        used_clocks: BTreeSet::new(),
        used_data_fields: BTreeSet::new(),
        used_tolerances: BTreeSet::new(),
        unmatched_opcodes: BTreeSet::new(),
        unmatched_fields: BTreeSet::new(),
        used_timing: BTreeSet::new(),
        differences: Vec::new(),
    }
}

/// Checks schema 3 replies and received opcodes without a Golden Trace.
pub fn check_observations(scenario: &Scenario, observations: &[Observation]) -> Result<Comparison> {
    check_character_observations(scenario, observations, 0)
}

pub fn check_character_observations(
    scenario: &Scenario,
    observations: &[Observation],
    character_guid: u64,
) -> Result<Comparison> {
    scenario.validate()?;
    ensure!(
        scenario.schema_version == 3,
        "single-Character check requires schema 3"
    );
    let header = Header {
        schema_version: scenario.schema_version,
        character_guid,
        characters: BTreeMap::new(),
        scenario: scenario.id.clone(),
        behavior: scenario.behavior.clone(),
        scenario_sha256: crate::trace::Sha256Digest::of(b""),
        recorded_at_unix_ms: 0,
        origin: crate::trace::Origin::Candidate {
            adapter: "observations".into(),
        },
    };
    let trace = Trace::record(header, observations)?;
    let trace = scoped_trace(scenario, &trace, &scenario.rules)?;
    let mut comparator = comparator(&scenario.rules, (0, 0));
    comparator.packets(scenario, &TraceView::of(&trace), false, true);
    comparator.finish(&[])
}

pub fn check_multi_observations(
    scenario: &Scenario,
    observations: &[Observation],
    characters: &BTreeMap<String, u64>,
) -> Result<Comparison> {
    scenario.validate()?;
    ensure!(
        scenario.schema_version == 4,
        "named Character check requires schema 4"
    );
    let header = Header {
        schema_version: 4,
        character_guid: 0,
        characters: characters.clone(),
        scenario: scenario.id.clone(),
        behavior: scenario.behavior.clone(),
        scenario_sha256: crate::trace::Sha256Digest::of(b""),
        recorded_at_unix_ms: 0,
        origin: crate::trace::Origin::Candidate {
            adapter: "observations".into(),
        },
    };
    let trace = scoped_trace(
        scenario,
        &Trace::record(header, observations)?,
        &scenario.rules,
    )?;
    let mut comparator = comparator(&scenario.rules, (0, 0));
    comparator.packets(scenario, &TraceView::of(&trace), false, true);
    comparator.finish(&[])
}

/// Deviations annotate rule differences; they never make is_match return true.
pub fn compare(
    expected: &GoldenTrace,
    actual: &Trace,
    deviations: &[DeliberateDeviation],
) -> Result<Comparison> {
    compare_with_rules(expected, actual, &expected.scenario().rules, deviations)
}

pub(crate) fn compare_with_rules(
    expected: &GoldenTrace,
    actual: &Trace,
    rules: &EquivalenceRules,
    deviations: &[DeliberateDeviation],
) -> Result<Comparison> {
    actual.validate()?;
    let scenario = expected.scenario();
    let expected = without_transports(expected.trace());
    let actual = without_transports(actual);
    compare_traces(
        scenario,
        rules,
        &TraceView::of(&expected),
        &TraceView::of(&actual),
        None,
        deviations,
    )
}

/// Compares two traces whose transports are stripped. `scoped` holds both again after
/// `character_scoped`, when the caller already has them.
fn compare_traces(
    scenario: &Scenario,
    rules: &EquivalenceRules,
    expected: &TraceView,
    actual: &TraceView,
    scoped: Option<(&TraceView, &TraceView)>,
    deviations: &[DeliberateDeviation],
) -> Result<Comparison> {
    let mut comparator = comparator(
        rules,
        (
            expected.header.recorded_at_unix_ms,
            actual.header.recorded_at_unix_ms,
        ),
    );
    if expected.header.scenario != actual.header.scenario
        || expected.header.behavior != actual.header.behavior
        || expected.header.scenario_sha256 != actual.header.scenario_sha256
        || expected.header.schema_version != actual.header.schema_version
    {
        comparator.difference(
            &Location {
                character: None,
                checkpoint: String::new(),
                stream: None,
                packet_index: None,
                path: vec!["header".into()],
                opcode: None,
            },
            "scenario_identity",
            "traces must record the same scenario revision and Behavior",
            None,
            None,
        );
        return comparator.finish(deviations);
    }
    if expected.header.character_guid != 0 && actual.header.character_guid != 0 {
        comparator
            .expected_guids
            .insert(expected.header.character_guid, actual.header.character_guid);
        comparator
            .actual_guids
            .insert(actual.header.character_guid, expected.header.character_guid);
    }
    if scenario.schema_version == 4 {
        ensure!(
            expected
                .header
                .characters
                .keys()
                .eq(actual.header.characters.keys()),
            "candidate Character set differs"
        );
        for (id, expected_guid) in &expected.header.characters {
            let actual_guid = actual.header.characters[id];
            ensure!(
                comparator
                    .expected_guids
                    .insert(*expected_guid, actual_guid)
                    .map_or(true, |guid| guid == actual_guid),
                "conflicting Character GUID mapping"
            );
            ensure!(
                comparator
                    .actual_guids
                    .insert(actual_guid, *expected_guid)
                    .map_or(true, |guid| guid == *expected_guid),
                "conflicting Character GUID mapping"
            );
        }
    }
    for step in &scenario.steps {
        let mut further_replies = Vec::new();
        let (id, opcode) = match &step.send {
            Some(ClientPacket::AuctionHello {
                target: Target::Fixture(id),
            }) => (id, 597),
            Some(ClientPacket::BankerActivate {
                target: Target::Fixture(id),
            }) => (id, 440),
            // A battlemaster hello answers with the list, or a notification below the level.
            Some(ClientPacket::BattlemasterHello {
                target: Target::Fixture(id),
            }) => {
                let replies = if let Some(actor) = step.character.as_deref() {
                    &step
                        .checkpoint
                        .for_character(actor)
                        .context("battlemaster actor checkpoint")?
                        .replies
                } else {
                    &step.checkpoint.replies
                };
                if !replies.contains(&573) {
                    continue;
                }
                (id, 573)
            }
            // A use answers with the used object's update; vmangos sends no reply opcode.
            Some(ClientPacket::GameobjUse {
                target: Target::Fixture(id),
            }) => (id, 169),
            // An accepted bind names the innkeeper in SMSG_PLAYERBOUND; a refused one is silent.
            Some(ClientPacket::BinderActivate {
                target: Target::Fixture(id),
            }) => {
                let replies = if let Some(actor) = step.character.as_deref() {
                    &step
                        .checkpoint
                        .for_character(actor)
                        .context("binder actor checkpoint")?
                        .replies
                } else {
                    &step.checkpoint.replies
                };
                if !replies.contains(&344) {
                    continue;
                }
                (id, 344)
            }
            Some(ClientPacket::Loot {
                target: Target::Fixture(id),
            }) => (id, 352),
            Some(ClientPacket::LootRelease {
                target: Target::Fixture(id),
            }) => (id, 353),
            Some(ClientPacket::QuestgiverStatus {
                target: Target::Fixture(id),
            }) => (id, 387),
            Some(ClientPacket::QuestgiverHello {
                target: Target::Fixture(id),
            }) => {
                let replies = if let Some(actor) = step.character.as_deref() {
                    &step
                        .checkpoint
                        .for_character(actor)
                        .context("quest actor checkpoint")?
                        .replies
                } else {
                    &step.checkpoint.replies
                };
                let Some(opcode) = replies.iter().find(|opcode| matches!(opcode, 389 | 392)) else {
                    continue;
                };
                (id, *opcode)
            }
            Some(ClientPacket::QuestgiverQuery {
                target: Target::Fixture(id),
                ..
            }) => {
                let replies = if let Some(actor) = step.character.as_deref() {
                    &step
                        .checkpoint
                        .for_character(actor)
                        .context("quest actor checkpoint")?
                        .replies
                } else {
                    &step.checkpoint.replies
                };
                if !replies.contains(&392) {
                    continue;
                }
                (id, 392)
            }
            Some(
                ClientPacket::QuestgiverComplete {
                    target: Target::Fixture(id),
                    ..
                }
                | ClientPacket::QuestgiverChooseReward {
                    target: Target::Fixture(id),
                    ..
                }
                | ClientPacket::QuestgiverRequestReward {
                    target: Target::Fixture(id),
                    ..
                },
            ) => {
                let replies = if let Some(actor) = step.character.as_deref() {
                    &step
                        .checkpoint
                        .for_character(actor)
                        .context("quest actor checkpoint")?
                        .replies
                } else {
                    &step.checkpoint.replies
                };
                let Some(opcode) = replies.iter().find(|opcode| matches!(opcode, 395 | 397)) else {
                    continue;
                };
                (id, *opcode)
            }
            Some(
                ClientPacket::GossipHello {
                    target: Target::Fixture(id),
                }
                | ClientPacket::GossipSelectOption {
                    target: Target::Fixture(id),
                    ..
                }
                | ClientPacket::TrainerList {
                    target: Target::Fixture(id),
                }
                | ClientPacket::TrainerBuySpell {
                    target: Target::Fixture(id),
                    ..
                },
            ) => {
                let replies = if let Some(actor) = step.character.as_deref() {
                    &step
                        .checkpoint
                        .for_character(actor)
                        .context("gossip or trainer actor checkpoint")?
                        .replies
                } else {
                    &step.checkpoint.replies
                };
                // A trainer that refuses the Character's class answers with gossip, a refused
                // purchase adds the failure reply, and a gossip option can open a trainer list or
                // ask for a fee, so one step can hold two replies that name the creature.
                let mut bound = replies
                    .iter()
                    .copied()
                    .filter(|opcode| matches!(opcode, 381 | 433 | 435 | 436 | 682));
                let Some(opcode) = bound.next() else {
                    continue;
                };
                further_replies.extend(bound);
                (id, opcode)
            }
            Some(ClientPacket::ListInventory {
                target: Target::Fixture(id),
            }) => (id, 415),
            Some(
                ClientPacket::BuyItem {
                    target: Target::Fixture(id),
                    ..
                }
                | ClientPacket::BuyItemInSlot {
                    target: Target::Fixture(id),
                    ..
                }
                | ClientPacket::SellItem {
                    target: Target::Fixture(id),
                    ..
                }
                | ClientPacket::BuybackItem {
                    target: Target::Fixture(id),
                    ..
                },
            ) => {
                let replies = if let Some(actor) = step.character.as_deref() {
                    &step
                        .checkpoint
                        .for_character(actor)
                        .context("vendor actor checkpoint")?
                        .replies
                } else {
                    &step.checkpoint.replies
                };
                let Some(opcode) = replies
                    .iter()
                    .find(|opcode| matches!(opcode, 417 | 420 | 421))
                else {
                    continue;
                };
                (id, *opcode)
            }
            _ => continue,
        };
        let character = step.character.as_deref();
        let fixtures = if let Some(character) = character {
            &scenario
                .characters
                .iter()
                .find(|item| item.id == character)
                .context("fixture actor")?
                .fixtures
        } else {
            &scenario.fixtures
        };
        let mut bindings = vec![(id, opcode, "guid")];
        bindings.extend(
            further_replies
                .into_iter()
                .map(|opcode| (id, opcode, "guid")),
        );
        if let Some(ClientPacket::SellItem { item, .. }) = &step.send {
            if opcode == 417 {
                bindings.push((item, opcode, "item"));
            }
        }
        for (id, opcode, field) in bindings {
            let entry = fixtures
                .iter()
                .find_map(|fixture| match fixture {
                    FixtureVerb::Creature {
                        id: fixture_id,
                        entry,
                        ..
                    }
                    | FixtureVerb::CreatureCorpse {
                        id: fixture_id,
                        entry,
                        ..
                    }
                    | FixtureVerb::Gameobject {
                        id: fixture_id,
                        entry,
                        ..
                    }
                    | FixtureVerb::Item {
                        id: fixture_id,
                        entry,
                        ..
                    } if fixture_id == id => Some(*entry),
                    _ => None,
                })
                .context("bound fixture")?;
            let position = duplicate_creature_position(fixtures, id);
            let expected_guid = opening_fixture_guid(expected, character, entry, position.as_ref());
            let actual_guid = opening_fixture_guid(actual, character, entry, position.as_ref());
            let location = Location {
                character: character.map(str::to_owned),
                checkpoint: step.id.clone(),
                stream: Some(Stream::Reply(step.id.clone())),
                packet_index: None,
                path: vec![field.into()],
                opcode: Some(opcode),
            };
            match (expected_guid, actual_guid) {
                (Some(expected_guid), Some(actual_guid)) => {
                    comparator.field(
                        opcode,
                        &location,
                        &Field::Guid(expected_guid),
                        &Field::Guid(actual_guid),
                    );
                    // A chair teleports its user and changes the user's stand state. The
                    // opening still binds the chair, but the VALUES update names the sitter.
                    let seat = matches!(step.send, Some(ClientPacket::GameobjUse { .. }))
                        && character.is_none()
                        && step.checkpoint.replies.starts_with(&[669, 199]);
                    for (trace, guid) in [(expected, expected_guid), (actual, actual_guid)] {
                        let guid = if seat {
                            trace.header.character_guid
                        } else {
                            guid
                        };
                        for packet in trace.packets.iter().filter(|packet| {
                            packet.checkpoint == step.id
                                && packet.character.as_deref() == character
                                && packet.opcode == opcode
                        }) {
                            for named in named_fixtures(packet, field) {
                                if named != Some(&Field::Guid(guid)) {
                                    comparator.difference(
                                        &location,
                                        "fixture_guid",
                                        "reply must name its bound fixture",
                                        Some(&Field::Guid(guid)),
                                        named,
                                    );
                                }
                            }
                        }
                    }
                }
                _ => comparator.difference(
                    &location,
                    "fixture_guid",
                    "The reply must name its fixture from opening",
                    expected_guid.map(Field::Guid).as_ref(),
                    actual_guid.map(Field::Guid).as_ref(),
                ),
            }
        }
    }
    for create in &scenario.opening.fixture_creates {
        let actor = scenario
            .characters
            .iter()
            .find(|character| character.id == create.actor)
            .context("opening CREATE actor")?;
        let entry = actor
            .fixtures
            .iter()
            .find_map(|fixture| match fixture {
                FixtureVerb::Creature { id, entry, .. } if *id == create.fixture => Some(*entry),
                _ => None,
            })
            .context("opening CREATE fixture")?;
        let position = duplicate_creature_position(&actor.fixtures, &create.fixture);
        let expected_create =
            opening_fixture_guid(expected, Some(&create.actor), entry, position.as_ref())
                .and_then(|guid| opening_fixture_create(expected, &create.recipient, guid));
        let actual_create =
            opening_fixture_guid(actual, Some(&create.actor), entry, position.as_ref())
                .and_then(|guid| opening_fixture_create(actual, &create.recipient, guid));
        let location = Location {
            character: Some(create.recipient.clone()),
            checkpoint: "opening".into(),
            stream: Some(Stream::Opening),
            packet_index: None,
            path: vec!["objects".into(), create.fixture.clone()],
            opcode: Some(169),
        };
        match (&expected_create, &actual_create) {
            (Some(expected_create), Some(actual_create)) => {
                comparator.fields(169, &location, expected_create, actual_create)
            }
            _ => comparator.difference(
                &location,
                "opening_fixture_create",
                "viewer must receive the creature fixture CREATE during opening",
                expected_create.map(Field::Object).as_ref(),
                actual_create.map(Field::Object).as_ref(),
            ),
        }
    }
    let computed;
    let views;
    let (expected, actual) = match scoped {
        Some(scoped) => scoped,
        None => {
            computed = (
                character_scoped(scenario, expected, rules)?,
                character_scoped(scenario, actual, rules)?,
            );
            views = (
                computed.0.as_ref().map(TraceView::of),
                computed.1.as_ref().map(TraceView::of),
            );
            (
                views.0.as_ref().unwrap_or(expected),
                views.1.as_ref().unwrap_or(actual),
            )
        }
    };
    let expected_streams = comparator.packets(scenario, expected, true, true);
    let actual_streams = comparator.packets(scenario, actual, false, false);
    let mut keys: Vec<_> = expected_streams
        .keys()
        .chain(actual_streams.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    keys.sort_by_key(|key| scenario.steps.iter().position(|step| step.id == key.0));
    for key in keys {
        let e = expected_streams
            .get(key)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let a = actual_streams
            .get(key)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for (ei, ai) in align(e.len(), a.len(), |i, j| {
            comparator
                .packet_matches(e[i], a[j])
                .then(|| equal_fields(&e[i].fields, &a[j].fields))
        }) {
            let ep = ei.map(|i| e[i]);
            let ap = ai.map(|i| a[i]);
            let packet = ep.or(ap).unwrap();
            let location = Location {
                character: key.1.clone(),
                checkpoint: key.0.clone(),
                stream: Some(key.2.clone()),
                packet_index: ei.or(ai),
                path: Vec::new(),
                opcode: Some(packet.opcode),
            };
            let mut update_location = location.clone();
            if let Some(field) = &key.3 {
                update_location.path =
                    vec!["objects".into(), "0".into(), "values".into(), field.clone()];
            }
            match (ep, ap) {
                (Some(e), Some(a))
                    if e.stream != Stream::Malformed && a.stream != Stream::Malformed =>
                {
                    if let Some((_, rule)) = rules
                        .packet_timing
                        .iter()
                        .enumerate()
                        .filter(|(_, rule)| {
                            if rule.values_only {
                                rule.applies(e) && rule.applies(a)
                            } else {
                                rule.applies(e) || rule.applies(a)
                            }
                        })
                        .inspect(|(index, _)| {
                            comparator.used_timing.insert(*index);
                        })
                        .max_by_key(|(_, rule)| rule.path.len())
                    {
                        if !matches!((e.received_after_ms, a.received_after_ms), (Some(e), Some(a)) if e.abs_diff(a) <= rule.tolerance_ms)
                        {
                            comparator.difference(
                                &update_location,
                                &rule.name,
                                &rule.reason,
                                e.received_after_ms.map(Field::TimeMs).as_ref(),
                                a.received_after_ms.map(Field::TimeMs).as_ref(),
                            );
                        }
                    }
                    comparator.fields(e.opcode, &location, &e.fields, &a.fields);
                }
                (Some(_), Some(_)) => (),
                _ => {
                    comparator
                        .unmatched_opcodes
                        .insert((packet.character.clone(), packet.opcode));
                    for (opcode, path) in rules
                        .identities
                        .iter()
                        .chain(&rules.data_fields)
                        .map(|rule| (rule.opcode, &rule.path))
                        .chain(rules.clocks.iter().map(|rule| (rule.opcode, &rule.path)))
                        .chain(rules.random.iter().map(|rule| (rule.opcode, &rule.path)))
                        .chain(
                            rules
                                .tolerances
                                .iter()
                                .map(|rule| (rule.opcode, &rule.path)),
                        )
                    {
                        if opcode == packet.opcode && field_at(&packet.fields, path).is_some() {
                            comparator.unmatched_fields.insert((
                                packet.character.clone(),
                                opcode,
                                path.clone(),
                            ));
                        }
                    }
                    for rule in &rules.packet_timing {
                        if rule.applies(packet) && !rule.path.is_empty() {
                            comparator.unmatched_fields.insert((
                                packet.character.clone(),
                                rule.opcode,
                                rule.path.clone(),
                            ));
                        }
                    }
                    comparator.difference(
                        &update_location,
                        if ep.is_some() {
                            "missing_packet"
                        } else {
                            "extra_packet"
                        },
                        "packets must align by opcode and mapped subject GUID in stream order",
                        ep.map(|p| Field::Unsigned(p.opcode.into())).as_ref(),
                        ap.map(|p| Field::Unsigned(p.opcode.into())).as_ref(),
                    );
                }
            }
        }
    }
    for (index, rule) in rules.random.iter().enumerate() {
        if !comparator.used_random.contains(&index)
            && !comparator.unmatched_field(&rule.character, rule.opcode, &rule.path)
        {
            comparator.difference(
                &Location {
                    character: rule.character.clone(),
                    checkpoint: String::new(),
                    stream: None,
                    packet_index: None,
                    path: rule.path.clone(),
                    opcode: Some(rule.opcode),
                },
                &rule.name,
                "random rule did not match a compared field",
                None,
                None,
            );
        }
    }
    let random_values = std::mem::take(&mut comparator.random_values);
    for (index, location, expected, actual) in &random_values {
        let rule = &rules.random[*index];
        let Some(linked) = &rule.same_as else {
            continue;
        };
        let linked = rules.random.iter().position(|other| &other.name == linked);
        if !random_values.iter().any(|(other, other_location, e, a)| {
            Some(*other) == linked
                && other_location.character == location.character
                && e == expected
                && a == actual
        }) {
            comparator.difference(
                location,
                &rule.name,
                "random value differs from the value its same_as rule matched",
                Some(expected),
                Some(actual),
            );
        }
    }
    for (index, rule) in rules.identities.iter().enumerate() {
        if !comparator.used_identities.contains(&index)
            && !comparator.unmatched_field(&rule.character, rule.opcode, &rule.path)
        {
            comparator.difference(
                &Location {
                    character: rule.character.clone(),
                    checkpoint: String::new(),
                    stream: None,
                    packet_index: None,
                    path: rule.path.clone(),
                    opcode: Some(rule.opcode),
                },
                &rule.name,
                "identity rule did not match a compared field",
                None,
                None,
            );
        }
    }
    for (index, rule) in rules.clocks.iter().enumerate() {
        if !comparator.used_clocks.contains(&index)
            && !comparator.unmatched_field(&rule.character, rule.opcode, &rule.path)
        {
            comparator.difference(
                &Location {
                    character: rule.character.clone(),
                    checkpoint: String::new(),
                    stream: None,
                    packet_index: None,
                    path: rule.path.clone(),
                    opcode: Some(rule.opcode),
                },
                &rule.name,
                "clock rule did not match a compared field",
                None,
                None,
            );
        }
    }
    for (index, rule) in rules.packet_timing.iter().enumerate() {
        if !comparator.used_timing.contains(&index)
            && !(if rule.path.is_empty() {
                comparator.unmatched_opcode(&rule.character, rule.opcode)
            } else {
                comparator.unmatched_field(&rule.character, rule.opcode, &rule.path)
            })
        {
            comparator.difference(
                &Location {
                    character: rule.character.clone(),
                    checkpoint: String::new(),
                    stream: None,
                    packet_index: None,
                    path: rule.path.clone(),
                    opcode: Some(rule.opcode),
                },
                &rule.name,
                "packet timing rule did not match a compared packet",
                None,
                None,
            );
        }
    }
    for (index, rule) in rules.data_fields.iter().enumerate() {
        if !comparator.used_data_fields.contains(&index)
            && !comparator.unmatched_field(&rule.character, rule.opcode, &rule.path)
        {
            comparator.difference(
                &Location {
                    character: rule.character.clone(),
                    checkpoint: String::new(),
                    stream: None,
                    packet_index: None,
                    path: rule.path.clone(),
                    opcode: Some(rule.opcode),
                },
                &rule.name,
                "data field rule did not match a compared field",
                None,
                None,
            );
        }
    }
    for (index, rule) in rules.tolerances.iter().enumerate() {
        if !comparator.used_tolerances.contains(&index)
            && !comparator.unmatched_field(&rule.character, rule.opcode, &rule.path)
        {
            comparator.difference(
                &Location {
                    character: rule.character.clone(),
                    checkpoint: String::new(),
                    stream: None,
                    packet_index: None,
                    path: rule.path.clone(),
                    opcode: Some(rule.opcode),
                },
                &rule.name,
                "tolerance rule did not match a compared field",
                None,
                None,
            );
        }
    }
    let mut comparison = comparator.finish(deviations)?;
    if let Some(spec) = &scenario.rolls {
        if let Some(recording) = &actual.roll_check {
            recording.validate(spec)?;
        }
        if actual.roll_check.is_none()
            || matches!(
                &actual.header.origin,
                crate::trace::Origin::Candidate { .. }
            )
        {
            comparison.differences.push(Difference {
                classification: DifferenceClass::Rule, character: None,
                checkpoint: "roll_sample".into(), stream: Some(Stream::Broadcast("swings".into())),
                packet_index: None, field_path: vec!["outcomes".into()], opcode: Some(0x014a), deviations: vec![],
                rule: "white_melee_sample".into(), reason: "TCP roll collection is not implemented; packet witnesses cannot establish roll rates".into(),
                expected: Some(crate::trace::RecordedField::Unsigned(u64::from(spec.samples_per_level))), actual: None,
            });
        }
    }
    if let Some(spec) = &scenario.spell_rolls {
        if let Some(recording) = &actual.spell_roll_check {
            recording.validate(spec)?;
        }
        if actual.spell_roll_check.is_none()
            || matches!(
                &actual.header.origin,
                crate::trace::Origin::Candidate { .. }
            )
        {
            comparison.differences.push(Difference {
                classification: DifferenceClass::Rule, character: None,
                checkpoint: "roll_sample".into(), stream: Some(Stream::Broadcast("casts".into())),
                packet_index: None, field_path: vec!["outcomes".into()], opcode: Some(0x0250), deviations: vec![],
                rule: "spell_sample".into(), reason: "TCP spell roll collection is not implemented; packet witnesses cannot establish roll rates".into(),
                expected: Some(crate::trace::RecordedField::Unsigned(u64::from(spec.samples_per_level))), actual: None,
            });
        }
    }
    Ok(comparison)
}

/// Schema 3 callers supply decoded observations and capture time without server provenance.
pub fn compare_observations(
    expected: &GoldenTrace,
    observations: &[Observation],
    recorded_at_unix_ms: u64,
    deviations: &[DeliberateDeviation],
) -> Result<Comparison> {
    ensure!(
        expected.scenario().schema_version == 3,
        "single-Character comparison requires schema 3"
    );
    let mut header = expected.trace().header.clone();
    header.origin = crate::trace::Origin::Candidate {
        adapter: "observations".into(),
    };
    header.recorded_at_unix_ms = recorded_at_unix_ms;
    header.character_guid = 0;
    compare(expected, &Trace::record(header, observations)?, deviations)
}

/// Supplies the schema 3 actor identity used by Character scope rules.
pub fn compare_character_observations(
    expected: &GoldenTrace,
    observations: &[Observation],
    character_guid: u64,
    recorded_at_unix_ms: u64,
    deviations: &[DeliberateDeviation],
) -> Result<Comparison> {
    ensure!(
        expected.scenario().schema_version == 3,
        "single-Character comparison requires schema 3"
    );
    let mut header = expected.trace().header.clone();
    header.character_guid = character_guid;
    header.origin = crate::trace::Origin::Candidate {
        adapter: "observations".into(),
    };
    header.recorded_at_unix_ms = recorded_at_unix_ms;
    compare(expected, &Trace::record(header, observations)?, deviations)
}

pub fn compare_multi_observations(
    expected: &GoldenTrace,
    observations: &[Observation],
    characters: &BTreeMap<String, u64>,
    recorded_at_unix_ms: u64,
    deviations: &[DeliberateDeviation],
) -> Result<Comparison> {
    ensure!(
        expected.scenario().schema_version == 4,
        "named Character comparison requires schema 4"
    );
    let mut header = expected.trace().header.clone();
    header.character_guid = 0;
    header.characters = characters.clone();
    header.origin = crate::trace::Origin::Candidate {
        adapter: "observations".into(),
    };
    header.recorded_at_unix_ms = recorded_at_unix_ms;
    compare(expected, &Trace::record(header, observations)?, deviations)
}

#[cfg(test)]
mod tests {
    use super::{compare, kept_packets, scoped_trace, search_alignment, PreparedGolden};
    use crate::trace::RecordedField as Field;

    #[test]
    fn kept_packets_count_from_the_start_and_then_from_the_end() {
        let template = crate::catalogue::get("stand_state")
            .unwrap()
            .trace()
            .packets[0]
            .clone();
        let packet = |time| {
            let mut packet = template.clone();
            packet.received_after_ms = Some(time);
            packet
        };
        let packets: Vec<_> = (0..4).map(packet).collect();
        assert_eq!(kept_packets(&packets, &packets), (4, 0));
        assert_eq!(kept_packets(&packets, &packets[..3]), (3, 0));
        assert_eq!(kept_packets(&packets, &packets[1..]), (0, 3));
        let mut changed = packets.clone();
        changed[1] = packet(9);
        assert_eq!(kept_packets(&packets, &changed), (1, 2));
        let mut duplicated = packets.clone();
        duplicated.insert(2, packets[2].clone());
        assert_eq!(kept_packets(&packets, &duplicated), (3, 1));
        // Equal neighbours: the start takes every packet it can, and the end takes the rest, so
        // dropping either of two equal packets gives the same counts.
        let equal = [packet(0), packet(0), packet(1)];
        assert_eq!(kept_packets(&equal, &equal[1..]), (1, 1));
        assert_eq!(kept_packets(&equal, &[packet(0), packet(1)]), (1, 1));
        assert_eq!(kept_packets(&equal[..2], &equal[..1]), (1, 0));
        assert_eq!(kept_packets(&equal[..2], &equal[1..2]), (1, 0));
    }

    /// The strictness analyzer compares through a prepared golden. Every kind of mutation it makes
    /// must compare, and scope, exactly as the whole trace does: for one Character, and for two
    /// that exclude their own updates and keep every object.
    #[test]
    fn prepared_golden_compares_and_scopes_as_the_whole_trace_does() {
        for id in ["stand_state", "duel_response"] {
            prepared_golden_matches_the_whole_trace(id);
        }
    }

    fn prepared_golden_matches_the_whole_trace(id: &str) {
        let golden = crate::catalogue::get(id).unwrap();
        let rules = &golden.scenario().rules;
        assert!(rules.character_scope.is_some());
        let prepared = PreparedGolden::new(&golden).unwrap();
        let trace = golden.trace();
        let scoped = scoped_trace(golden.scenario(), trace, rules).unwrap();
        let mut candidates = vec![trace.clone()];
        for index in 0..trace.packets.len() {
            let mut candidate = trace.clone();
            candidate.packets.remove(index);
            candidates.push(candidate);
            let mut candidate = trace.clone();
            candidate
                .packets
                .insert(index, trace.packets[index].clone());
            candidates.push(candidate);
            if index + 1 < trace.packets.len() {
                let mut candidate = trace.clone();
                candidate.packets.swap(index, index + 1);
                candidates.push(candidate);
            }
            let mut candidate = trace.clone();
            let received = &mut candidate.packets[index].received_after_ms;
            *received = Some(received.unwrap_or_default() + 1_000);
            candidates.push(candidate);
            // An object becomes a transport, which the comparison leaves out.
            for guid in [(0x1fc0_u64 << 48) | 1, 0xf130_0000_0000_0001] {
                let mut candidate = trace.clone();
                if let Some(Field::List(objects)) =
                    candidate.packets[index].fields.get_mut("objects")
                {
                    if let Some(Field::Object(object)) = objects.first_mut() {
                        object.insert("guid".into(), Field::Guid(guid));
                        candidates.push(candidate);
                    }
                }
            }
        }
        let text = |comparison: anyhow::Result<super::Comparison>| {
            comparison
                .map(|comparison| serde_json::to_string(&comparison).unwrap())
                .map_err(|error| error.to_string())
        };
        for candidate in &candidates {
            assert_eq!(
                text(prepared.compare(candidate)),
                text(compare(&golden, candidate, &[]))
            );
            assert_eq!(
                prepared.same_when_scoped(candidate).unwrap(),
                scoped_trace(golden.scenario(), candidate, rules).unwrap() == scoped
            );
        }
    }

    /// The shortcut in `align` returns the diagonal whenever every item pairs with the one at its
    /// own index. The full search must agree, whatever the other pairs score.
    #[test]
    fn full_search_keeps_the_diagonal_when_every_item_pairs_with_its_own_index() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..2_000 {
            let len = (next() % 9) as usize;
            let scores: Vec<Option<usize>> = (0..len * len)
                .map(|index| {
                    let value = next();
                    (index % (len + 1) == 0 || value % 3 != 0).then_some((value >> 8) as usize % 5)
                })
                .collect();
            let pairs = search_alignment(len, len, |i, j| scores[i * len + j]);
            assert_eq!(
                pairs,
                (0..len).map(|i| (Some(i), Some(i))).collect::<Vec<_>>(),
                "{scores:?}"
            );
        }
    }
}
