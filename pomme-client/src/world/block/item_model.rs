//! Vanilla `ItemModel`: an item definition's tree of `condition`, `select`
//! and `range_dispatch` nodes over `model` leaves, evaluated per stack
//! (`ItemModelResolver`). Every combination of leaves the tree can reach is
//! baked as one mesh, keyed by the definition and the combination; the one a
//! stack with no context reaches keeps the definition's own key.

use std::collections::HashMap;

use glam::Mat4;
use pomme_item::ItemStackData;
use pomme_item::components::{BlockItemStateProperties, ChargedProjectiles, CustomModelData};
use pomme_registry::builtin::{DataComponentKind, ItemKind};

use super::model::{
    ModelPart, node_property, node_type, parse_item_transformation, strip_mc_prefix,
};

/// The most leaf combinations one definition bakes; a tree reaching more
/// draws its default for the rest.
const MAX_COMBINATIONS: usize = 128;

/// Vanilla `ItemDisplayContext`, by its serialized name: the contexts Pomme
/// draws items in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayContext {
    #[default]
    None,
    ThirdPersonLeftHand,
    ThirdPersonRightHand,
    FirstPersonLeftHand,
    FirstPersonRightHand,
    Gui,
    Ground,
    Fixed,
}

impl DisplayContext {
    /// The hand context of an arm, in first or third person.
    pub fn hand(first_person: bool, right_arm: bool) -> Self {
        match (first_person, right_arm) {
            (true, true) => Self::FirstPersonRightHand,
            (true, false) => Self::FirstPersonLeftHand,
            (false, true) => Self::ThirdPersonRightHand,
            (false, false) => Self::ThirdPersonLeftHand,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ThirdPersonLeftHand => "thirdperson_lefthand",
            Self::ThirdPersonRightHand => "thirdperson_righthand",
            Self::FirstPersonLeftHand => "firstperson_lefthand",
            Self::FirstPersonRightHand => "firstperson_righthand",
            Self::Gui => "gui",
            Self::Ground => "ground",
            Self::Fixed => "fixed",
        }
    }
}

/// The holder's use of the stack drawn (`getUseItem() == itemStack`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemUse {
    pub duration: i32,
    pub remaining: i32,
}

/// The living entity holding the stack drawn, as the properties read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemHolder {
    pub using: Option<ItemUse>,
    /// The local player's selected stack (`IsSelected`).
    pub selected: bool,
    pub right_handed: bool,
}

impl ItemHolder {
    /// A right-handed holder using and selecting nothing: the local player
    /// owning a GUI icon (`GuiGraphics.item`), or a mob.
    // TODO: the holder's own main arm.
    pub const RIGHT_HANDED: Self = Self {
        using: None,
        selected: false,
        right_handed: true,
    };
}

/// Where and by whom a stack is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemContext {
    pub display: DisplayContext,
    pub holder: Option<ItemHolder>,
}

impl ItemContext {
    pub const fn new(display: DisplayContext, holder: Option<ItemHolder>) -> Self {
        Self { display, holder }
    }
}

// TODO: `carried`, `extended_view`, `keybind_down`, `view_entity`,
// `fishing_rod/cast`, `bundle/has_selected_item` and `component` read
// false; `trim_material`, `context_dimension`, `context_entity_type`,
// `local_time` and `component` select their fallback; `cooldown`,
// `compass`, `time`, `crossbow/pull` and `bundle/fullness` read 0.
#[derive(Clone, Debug)]
enum Condition {
    UsingItem,
    Broken,
    Damaged,
    HasComponent {
        kind: Option<DataComponentKind>,
        ignore_default: bool,
    },
    CustomModelData(usize),
    Selected,
    Unsupported,
}

#[derive(Clone, Debug)]
enum Select {
    DisplayContext,
    Charge,
    BlockState(String),
    CustomModelData(usize),
    MainHand,
    Unsupported,
}

#[derive(Clone, Debug)]
enum Range {
    UseDuration { remaining: bool },
    UseCycle(f32),
    Damage { normalize: bool },
    Count { normalize: bool },
    CustomModelData(usize),
    Unsupported,
}

#[derive(Clone, Debug)]
enum Node {
    /// A `model`, by its index in the tree's parts.
    Model(usize),
    /// A `special` renderer, drawn as the item's own mesh, by its `base`.
    Special(usize),
    Composite(Vec<Node>),
    Condition {
        property: Condition,
        on_true: Box<Node>,
        on_false: Box<Node>,
    },
    Select {
        property: Select,
        cases: Vec<(String, Node)>,
        fallback: Box<Node>,
    },
    Range {
        property: Range,
        scale: f32,
        /// By threshold, ascending.
        entries: Vec<(f32, Node)>,
        fallback: Box<Node>,
    },
    Empty,
}

/// The leaves a stack reaches: its mesh, and the model whose `display`
/// places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedItem {
    pub model: String,
    pub display: Option<String>,
}

/// An item definition's model tree and the meshes its leaf combinations bake
/// under.
#[derive(Debug)]
pub struct ItemModelTree {
    name: String,
    parts: Vec<ModelPart>,
    specials: Vec<bool>,
    root: Node,
    keys: HashMap<Vec<usize>, String>,
}

impl ItemModelTree {
    /// The definition `name`'s tree, from its JSON.
    pub(super) fn parse(name: &str, json: &serde_json::Value) -> Self {
        let mut tree = Self {
            name: name.to_owned(),
            parts: Vec::new(),
            specials: Vec::new(),
            root: Node::Empty,
            keys: HashMap::new(),
        };
        tree.root = json
            .get("model")
            .map_or(Node::Empty, |node| tree.parse_node(node, None));
        tree
    }

    fn parse_node(&mut self, node: &serde_json::Value, parent: Option<Mat4>) -> Node {
        let own = node.get("transformation").map(parse_item_transformation);
        let transform = match (parent, own) {
            (_, Some(None)) => {
                tracing::warn!(
                    "{}: skipping an item-model node with an unsupported transformation",
                    self.name
                );
                return Node::Empty;
            }
            (Some(parent), Some(Some(own))) => Some(parent * own),
            (parent, own) => parent.or(own.flatten()),
        };
        match node_type(node) {
            Some("model") => match node.get("model").and_then(serde_json::Value::as_str) {
                Some(path) => Node::Model(self.push_part(path, transform, node, false)),
                None => Node::Empty,
            },
            Some("special") => match node.get("base").and_then(serde_json::Value::as_str) {
                Some(base) => Node::Special(self.push_part(base, transform, node, true)),
                None => Node::Empty,
            },
            Some("composite") => Node::Composite(
                node.get("models")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|child| self.parse_node(child, transform))
                    .collect(),
            ),
            Some("condition") => Node::Condition {
                property: Condition::parse(node),
                on_true: Box::new(self.parse_child(node, "on_true", transform)),
                on_false: Box::new(self.parse_child(node, "on_false", transform)),
            },
            Some("select") => {
                let mut cases = Vec::new();
                for case in node
                    .get("cases")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let (Some(when), Some(model)) = (case.get("when"), case.get("model")) else {
                        continue;
                    };
                    let model = self.parse_node(model, transform);
                    let whens: Vec<String> = match when {
                        serde_json::Value::Array(whens) => {
                            whens.iter().filter_map(select_value).collect()
                        }
                        when => select_value(when).into_iter().collect(),
                    };
                    // One parse per case; each value shares its leaves.
                    for when in whens {
                        cases.push((when, model.clone()));
                    }
                }
                Node::Select {
                    property: Select::parse(node),
                    cases,
                    fallback: Box::new(self.parse_child(node, "fallback", transform)),
                }
            }
            Some("range_dispatch") => {
                let mut entries: Vec<(f32, Node)> = node
                    .get("entries")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| {
                        let threshold = entry.get("threshold")?.as_f64()? as f32;
                        Some((threshold, self.parse_node(entry.get("model")?, transform)))
                    })
                    .collect();
                entries.sort_by(|a, b| a.0.total_cmp(&b.0));
                Node::Range {
                    property: Range::parse(node),
                    scale: node
                        .get("scale")
                        .and_then(serde_json::Value::as_f64)
                        .map_or(1.0, |scale| scale as f32),
                    entries,
                    fallback: Box::new(self.parse_child(node, "fallback", transform)),
                }
            }
            _ => Node::Empty,
        }
    }

    fn parse_child(&mut self, node: &serde_json::Value, key: &str, parent: Option<Mat4>) -> Node {
        node.get(key)
            .map_or(Node::Empty, |child| self.parse_node(child, parent))
    }

    fn push_part(
        &mut self,
        path: &str,
        transform: Option<Mat4>,
        node: &serde_json::Value,
        special: bool,
    ) -> usize {
        self.parts.push(ModelPart {
            path: strip_mc_prefix(path).to_string(),
            transform,
            tints: node
                .get("tints")
                .and_then(serde_json::Value::as_array)
                .cloned()
                .unwrap_or_default(),
        });
        self.specials.push(special);
        self.parts.len() - 1
    }

    /// Each leaf combination to bake, with its key and parts: the one a
    /// stack with no context reaches under the definition's own key.
    pub(super) fn meshes(&mut self) -> Vec<(String, Vec<ModelPart>)> {
        let default = self.leaves(None, &ItemContext::default());
        let mut combinations = self.root.combinations();
        if combinations.len() > MAX_COMBINATIONS {
            tracing::warn!(
                "{}: {} item-model combinations; baking the first {MAX_COMBINATIONS}",
                self.name,
                combinations.len()
            );
            combinations.truncate(MAX_COMBINATIONS);
        }
        self.keys.insert(default.clone(), self.name.clone());
        let mut index = 0;
        for leaves in combinations {
            if self.keys.contains_key(&leaves) || leaves.iter().any(|&leaf| self.specials[leaf]) {
                continue;
            }
            index += 1;
            self.keys.insert(leaves, format!("{}#{index}", self.name));
        }
        self.keys
            .iter()
            .map(|(leaves, key)| {
                let parts = leaves.iter().map(|&i| self.parts[i].clone()).collect();
                (key.clone(), parts)
            })
            .collect()
    }

    fn leaves(&self, stack: Option<&ItemStackData>, context: &ItemContext) -> Vec<usize> {
        let mut leaves = Vec::new();
        self.root.collect(stack, context, &mut leaves);
        leaves
    }

    /// The mesh `stack` draws with in `context`, and its display model.
    pub fn resolve(&self, stack: &ItemStackData, context: &ItemContext) -> ResolvedItem {
        let leaves = self.leaves(Some(stack), context);
        let special = leaves.iter().any(|&leaf| self.specials[leaf]);
        ResolvedItem {
            model: (!special)
                .then(|| self.keys.get(&leaves))
                .flatten()
                .unwrap_or(&self.name)
                .clone(),
            display: leaves.first().map(|&leaf| self.parts[leaf].path.clone()),
        }
    }
}

/// A `when` as its string form; values that aren't strings never match.
fn select_value(value: &serde_json::Value) -> Option<String> {
    value.as_str().map(|s| strip_mc_prefix(s).to_owned())
}

impl Node {
    /// Vanilla `ItemModel.update`: the leaves `stack` reaches, in order.
    fn collect(&self, stack: Option<&ItemStackData>, context: &ItemContext, out: &mut Vec<usize>) {
        match self {
            Self::Model(leaf) | Self::Special(leaf) => out.push(*leaf),
            Self::Composite(children) => {
                for child in children {
                    child.collect(stack, context, out);
                }
            }
            Self::Condition {
                property,
                on_true,
                on_false,
            } => {
                let node = if property.get(stack, context) {
                    on_true
                } else {
                    on_false
                };
                node.collect(stack, context, out);
            }
            Self::Select {
                property,
                cases,
                fallback,
            } => {
                let value = property.get(stack, context);
                cases
                    .iter()
                    .find(|(when, _)| value.as_deref() == Some(when.as_str()))
                    .map_or(&**fallback, |(_, node)| node)
                    .collect(stack, context, out);
            }
            Self::Range {
                property,
                scale,
                entries,
                fallback,
            } => {
                // `RangeSelectItemModel.lastIndexLessOrEqual`.
                let value = property.get(stack, context) * scale;
                let entry = (!value.is_nan())
                    .then(|| {
                        entries
                            .iter()
                            .rev()
                            .find(|(threshold, _)| *threshold <= value)
                    })
                    .flatten();
                entry
                    .map_or(&**fallback, |(_, node)| node)
                    .collect(stack, context, out);
            }
            Self::Empty => {}
        }
    }

    /// Every leaf combination the subtree can reach.
    fn combinations(&self) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = match self {
            Self::Model(leaf) | Self::Special(leaf) => vec![vec![*leaf]],
            Self::Composite(children) => children.iter().fold(vec![Vec::new()], |acc, child| {
                let child = child.combinations();
                acc.iter()
                    .flat_map(|prefix| {
                        child.iter().map(move |suffix| {
                            prefix.iter().chain(suffix).copied().collect::<Vec<_>>()
                        })
                    })
                    .take(MAX_COMBINATIONS + 1)
                    .collect()
            }),
            Self::Condition {
                on_true, on_false, ..
            } => [on_false, on_true]
                .into_iter()
                .flat_map(|node| node.combinations())
                .collect(),
            Self::Select {
                cases, fallback, ..
            } => cases
                .iter()
                .map(|(_, node)| node)
                .chain([&**fallback])
                .flat_map(Self::combinations)
                .collect(),
            Self::Range {
                entries, fallback, ..
            } => entries
                .iter()
                .map(|(_, node)| node)
                .chain([&**fallback])
                .flat_map(Self::combinations)
                .collect(),
            Self::Empty => vec![Vec::new()],
        };
        out.dedup();
        out
    }
}

fn index(node: &serde_json::Value) -> usize {
    node.get("index")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as usize
}

fn flag(node: &serde_json::Value, key: &str, default: bool) -> bool {
    node.get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(default)
}

impl Condition {
    fn parse(node: &serde_json::Value) -> Self {
        match node_property(node) {
            Some("using_item") => Self::UsingItem,
            Some("broken") => Self::Broken,
            Some("damaged") => Self::Damaged,
            Some("has_component") => Self::HasComponent {
                kind: node
                    .get("component")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|name| name.parse().ok()),
                ignore_default: flag(node, "ignore_default", false),
            },
            Some("custom_model_data") => Self::CustomModelData(index(node)),
            Some("selected") => Self::Selected,
            _ => Self::Unsupported,
        }
    }

    fn get(&self, stack: Option<&ItemStackData>, context: &ItemContext) -> bool {
        let holder = context.holder.as_ref();
        let Some(stack) = stack else {
            return false;
        };
        match self {
            Self::UsingItem => holder.is_some_and(|h| h.using.is_some()),
            Self::Broken => stack.next_damage_will_break(),
            // `ItemStack.isDamaged`.
            Self::Damaged => stack.durability().is_some_and(|(damage, _)| damage > 0),
            Self::HasComponent {
                kind,
                ignore_default,
            } => kind.is_some_and(|kind| {
                if *ignore_default {
                    stack.component_patch.get(kind).is_some()
                } else {
                    stack.has_component(kind)
                }
            }),
            Self::CustomModelData(i) => stack
                .component::<CustomModelData>()
                .is_some_and(|data| data.flags.get(*i) == Some(&true)),
            Self::Selected => holder.is_some_and(|h| h.selected),
            Self::Unsupported => false,
        }
    }
}

impl Select {
    fn parse(node: &serde_json::Value) -> Self {
        match node_property(node) {
            Some("display_context") => Self::DisplayContext,
            Some("charge_type") => Self::Charge,
            Some("block_state") => node
                .get("block_state_property")
                .and_then(serde_json::Value::as_str)
                .map_or(Self::Unsupported, |p| Self::BlockState(p.to_owned())),
            Some("custom_model_data") => Self::CustomModelData(index(node)),
            Some("main_hand") => Self::MainHand,
            _ => Self::Unsupported,
        }
    }

    fn get(&self, stack: Option<&ItemStackData>, context: &ItemContext) -> Option<String> {
        match self {
            Self::DisplayContext => Some(context.display.name().to_owned()),
            Self::Charge => {
                let projectiles = stack?.component::<ChargedProjectiles>();
                let items = projectiles.map(|p| p.items).unwrap_or_default();
                let charge = if items.is_empty() {
                    "none"
                } else if items.iter().any(|i| i.kind() == ItemKind::FireworkRocket) {
                    "rocket"
                } else {
                    "arrow"
                };
                Some(charge.to_owned())
            }
            Self::BlockState(property) => stack?
                .component::<BlockItemStateProperties>()?
                .properties
                .into_iter()
                .find_map(|(p, value)| (p == *property).then_some(value)),
            Self::CustomModelData(i) => stack?
                .component::<CustomModelData>()?
                .strings
                .get(*i)
                .cloned(),
            Self::MainHand => context
                .holder
                .map(|h| if h.right_handed { "right" } else { "left" }.to_owned()),
            Self::Unsupported => None,
        }
    }
}

impl Range {
    fn parse(node: &serde_json::Value) -> Self {
        match node_property(node) {
            Some("use_duration") => Self::UseDuration {
                remaining: flag(node, "remaining", false),
            },
            Some("use_cycle") => Self::UseCycle(
                node.get("period")
                    .and_then(serde_json::Value::as_f64)
                    .map_or(1.0, |p| p as f32),
            ),
            Some("damage") => Self::Damage {
                normalize: flag(node, "normalize", true),
            },
            Some("count") => Self::Count {
                normalize: flag(node, "normalize", true),
            },
            Some("custom_model_data") => Self::CustomModelData(index(node)),
            _ => Self::Unsupported,
        }
    }

    fn get(&self, stack: Option<&ItemStackData>, context: &ItemContext) -> f32 {
        let using = context.holder.and_then(|h| h.using);
        let Some(stack) = stack else {
            return 0.0;
        };
        // `Mth.clamp` of `value` to `0..=max`, or of its fraction of `max`.
        let scaled = |value: f32, max: f32, normalize: bool| {
            if normalize {
                (value / max).clamp(0.0, 1.0)
            } else {
                value.clamp(0.0, max)
            }
        };
        match self {
            Self::UseDuration { remaining } => using.map_or(0.0, |u| {
                if *remaining {
                    u.remaining as f32
                } else {
                    (u.duration - u.remaining) as f32
                }
            }),
            Self::UseCycle(period) => using.map_or(0.0, |u| u.remaining as f32 % period),
            Self::Damage { normalize } => {
                let (damage, max) = stack.durability().unwrap_or((0, 0));
                scaled(damage as f32, max as f32, *normalize)
            }
            Self::Count { normalize } => {
                let max = stack
                    .component::<pomme_item::components::MaxStackSize>()
                    .map_or(1, |m| m.count);
                scaled(stack.count as f32, max as f32, *normalize)
            }
            Self::CustomModelData(i) => stack
                .component::<CustomModelData>()
                .and_then(|data| data.floats.get(*i).copied())
                .unwrap_or(0.0),
            Self::Unsupported => 0.0,
        }
    }
}
