//! Vanilla `ItemModel`: an item definition's tree of `condition`, `select`
//! and `range_dispatch` nodes over `model` leaves, evaluated per stack
//! (`ItemModelResolver`). Every combination of leaves the tree can reach is
//! baked as one mesh, keyed by the definition and the combination; the one a
//! stack with no context reaches keeps the definition's own key.

use std::collections::{HashMap, HashSet};

use glam::Mat4;
use pomme_item::ItemStackData;
use pomme_item::components::{
    BlockItemStateProperties, ChargedProjectiles, CustomModelData, Damage, MaxDamage, MaxStackSize,
};
use pomme_registry::builtin::{DataComponentKind, ItemKind};

use super::model::{
    MISSING_ITEM, MISSING_MODEL, ModelPart, node_property, node_type, parse_item_transformation,
    strip_mc_prefix,
};

/// The most leaf combinations one definition bakes; a tree reaching more
/// draws its default for the rest.
// TODO: bake combinations on first draw, so no tree has a limit.
const MAX_COMBINATIONS: usize = 256;

/// Vanilla `ItemDisplayContext`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayContext {
    #[default]
    None,
    ThirdPersonLeftHand,
    ThirdPersonRightHand,
    FirstPersonLeftHand,
    FirstPersonRightHand,
    Head,
    Gui,
    Ground,
    Fixed,
    OnShelf,
}

impl DisplayContext {
    const ALL: [Self; 10] = [
        Self::None,
        Self::ThirdPersonLeftHand,
        Self::ThirdPersonRightHand,
        Self::FirstPersonLeftHand,
        Self::FirstPersonRightHand,
        Self::Head,
        Self::Gui,
        Self::Ground,
        Self::Fixed,
        Self::OnShelf,
    ];

    /// The hand context of an arm, in first or third person.
    pub fn hand(first_person: bool, right_arm: bool) -> Self {
        match (first_person, right_arm) {
            (true, true) => Self::FirstPersonRightHand,
            (true, false) => Self::FirstPersonLeftHand,
            (false, true) => Self::ThirdPersonRightHand,
            (false, false) => Self::ThirdPersonLeftHand,
        }
    }

    /// The context with `ItemDisplayContext` id `id`; past the last is `NONE`
    /// (`BY_ID`'s `ZERO` strategy).
    pub fn from_id(id: u8) -> Self {
        Self::ALL
            .get(usize::from(id))
            .copied()
            .unwrap_or(Self::None)
    }

    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::ThirdPersonLeftHand => "thirdperson_lefthand",
            Self::ThirdPersonRightHand => "thirdperson_righthand",
            Self::FirstPersonLeftHand => "firstperson_lefthand",
            Self::FirstPersonRightHand => "firstperson_righthand",
            Self::Head => "head",
            Self::Gui => "gui",
            Self::Ground => "ground",
            Self::Fixed => "fixed",
            Self::OnShelf => "on_shelf",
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemHolder {
    pub using: Option<ItemUse>,
    /// The local player's selected stack (`IsSelected`).
    pub selected: bool,
    pub right_handed: bool,
}

impl ItemHolder {
    /// A right-handed holder using and selecting nothing.
    // TODO: GUI icons stand for the local player, whose main arm and selected
    // stack vanilla reads; mobs, their own main arm.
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
// `fishing_rod/cast` and `component` read false; `trim_material`,
// `context_dimension`, `context_entity_type`, `local_time` and `component`
// select their fallback; `cooldown`, `compass`, `time`, `crossbow/pull` and
// `bundle/fullness` read 0.
#[derive(Clone, Debug)]
enum Condition {
    UsingItem,
    Broken,
    Damaged,
    HasComponent {
        kind: DataComponentKind,
        ignore_default: bool,
    },
    CustomModelData(usize),
    Selected,
    /// Reads false: `push_selected_icon` composes the selected stack.
    BundleHasSelectedItem,
    Unsupported,
}

#[derive(Clone, Debug)]
enum Select {
    DisplayContext,
    Charge,
    BlockState(String),
    CustomModelData(usize),
    MainHand,
    /// An identifier-valued property, whose `when`s are ids.
    UnsupportedId,
    /// `component`, whose `when`s are the component's values.
    UnsupportedComponent,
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
    /// `bundle/selected_item`, which `push_selected_icon` draws.
    SelectedItem,
    Empty,
}

/// The leaves a stack reaches: its mesh, and the model whose `display`
/// places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedItem {
    pub model: String,
    pub display: Option<String>,
    /// Drawn by a special renderer, as the item's own mesh.
    pub special: bool,
}

impl ResolvedItem {
    /// Vanilla `MissingItemModel`, untransformed.
    pub fn missing() -> Self {
        Self {
            model: MISSING_ITEM.to_owned(),
            display: Some(MISSING_MODEL.to_owned()),
            special: false,
        }
    }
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
    pub swap: SwapAnimation,
}

/// Vanilla `ClientItem.Properties`' two swap settings.
#[derive(Clone, Copy, Debug)]
pub struct SwapAnimation {
    /// `hand_animation_on_swap`.
    pub animated: bool,
    /// `swap_animation_scale`.
    pub scale: f32,
}

impl Default for SwapAnimation {
    fn default() -> Self {
        Self {
            animated: true,
            scale: 1.0,
        }
    }
}

impl ItemModelTree {
    /// The definition `name`'s tree, from its JSON, or why it doesn't decode
    /// (vanilla `ClientItem.CODEC`).
    pub(super) fn parse(name: &str, json: &serde_json::Value) -> Result<Self, String> {
        let mut tree = Self {
            name: name.to_owned(),
            parts: Vec::new(),
            specials: Vec::new(),
            root: Node::Empty,
            keys: HashMap::new(),
            swap: SwapAnimation::default(),
        };
        let default = SwapAnimation::default();
        tree.swap = SwapAnimation {
            animated: match json.get("hand_animation_on_swap") {
                Some(value) => value.as_bool().ok_or("bad `hand_animation_on_swap`")?,
                None => default.animated,
            },
            scale: match json.get("swap_animation_scale") {
                Some(value) => value.as_f64().ok_or("bad `swap_animation_scale`")? as f32,
                None => default.scale,
            },
        };
        let root = json.get("model").ok_or("no `model`")?;
        tree.root = tree.parse_node(root, None)?;
        Ok(tree)
    }

    fn parse_node(
        &mut self,
        node: &serde_json::Value,
        parent: Option<Mat4>,
    ) -> Result<Node, String> {
        let own = node.get("transformation").map(parse_item_transformation);
        let transform = match (parent, own) {
            (_, Some(None)) => {
                tracing::warn!(
                    "{}: skipping an item-model node with an unsupported transformation",
                    self.name
                );
                return Ok(Node::Empty);
            }
            (Some(parent), Some(Some(own))) => Some(parent * own),
            (parent, own) => parent.or(own.flatten()),
        };
        let node = match node_type(node) {
            Some("model") => {
                let path = string(node, "model")?;
                Node::Model(self.push_part(path, transform, node, false))
            }
            Some("special") => {
                // TODO: each renderer's own fields.
                let special = node_type(required(node, "model")?);
                if !special.is_some_and(|ty| SPECIAL_MODELS.contains(&ty)) {
                    return Err("an unknown special model".to_owned());
                }
                let base = string(node, "base")?;
                Node::Special(self.push_part(base, transform, node, true))
            }
            Some("composite") => Node::Composite(
                array(node, "models")?
                    .iter()
                    .map(|child| self.parse_node(child, transform))
                    .collect::<Result<_, _>>()?,
            ),
            Some("condition") => Node::Condition {
                property: Condition::parse(node)?,
                on_true: Box::new(self.parse_node(required(node, "on_true")?, transform)?),
                on_false: Box::new(self.parse_node(required(node, "on_false")?, transform)?),
            },
            Some("select") => {
                let property = Select::parse(node)?;
                let mut cases: Vec<(String, Node)> = Vec::new();
                // `SelectItemModelProperty.Type.validateCases`.
                let listed = array(node, "cases")?;
                if listed.is_empty() {
                    return Err("an empty case list".to_owned());
                }
                for case in listed {
                    let model = self.parse_node(required(case, "model")?, transform)?;
                    let whens = match required(case, "when")? {
                        serde_json::Value::Array(whens) if whens.is_empty() => {
                            return Err("an empty `when`".to_owned());
                        }
                        serde_json::Value::Array(whens) => whens.iter().collect(),
                        when => vec![when],
                    };
                    for when in whens {
                        let when = property.when(when)?;
                        if cases.iter().any(|(existing, _)| *existing == when) {
                            return Err(format!("a duplicate case `{when}`"));
                        }
                        cases.push((when, model.clone()));
                    }
                }
                Node::Select {
                    property,
                    cases,
                    fallback: Box::new(self.parse_fallback(node, transform)?),
                }
            }
            Some("range_dispatch") => {
                let property = Range::parse(node)?;
                let mut entries = array(node, "entries")?
                    .iter()
                    .map(|entry| {
                        let threshold = required(entry, "threshold")?
                            .as_f64()
                            .ok_or("a non-numeric `threshold`")?;
                        let model = self.parse_node(required(entry, "model")?, transform)?;
                        Ok((threshold as f32, model))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                entries.sort_by(|a, b| a.0.total_cmp(&b.0));
                Node::Range {
                    property,
                    scale: number(node, "scale", 1.0)?,
                    entries,
                    fallback: Box::new(self.parse_fallback(node, transform)?),
                }
            }
            Some("bundle/selected_item") => Node::SelectedItem,
            Some("empty") => Node::Empty,
            Some(other) => return Err(format!("unknown item model type `{other}`")),
            None => return Err("an item model without a `type`".to_owned()),
        };
        Ok(node)
    }

    /// A select's or range's `fallback`, or the missing model
    /// (`context.missingItemModel`) for none.
    fn parse_fallback(
        &mut self,
        node: &serde_json::Value,
        transform: Option<Mat4>,
    ) -> Result<Node, String> {
        match node.get("fallback") {
            Some(fallback) => self.parse_node(fallback, transform),
            None => Ok(Node::Model(self.push_part(
                MISSING_MODEL,
                transform,
                &serde_json::Value::Null,
                false,
            ))),
        }
    }

    /// The index of a leaf drawing `path`; identical leaves share one.
    fn push_part(
        &mut self,
        path: &str,
        transform: Option<Mat4>,
        node: &serde_json::Value,
        special: bool,
    ) -> usize {
        let part = ModelPart {
            path: strip_mc_prefix(path).to_string(),
            transform,
            tints: node
                .get("tints")
                .and_then(serde_json::Value::as_array)
                .cloned()
                .unwrap_or_default(),
        };
        if let Some(index) =
            (0..self.parts.len()).find(|&i| self.parts[i] == part && self.specials[i] == special)
        {
            return index;
        }
        self.parts.push(part);
        self.specials.push(special);
        self.parts.len() - 1
    }

    /// Every leaf's part.
    pub(super) fn parts(&self) -> &[ModelPart] {
        &self.parts
    }

    /// Each leaf combination to bake, with its key and parts: the one a
    /// stack with no context reaches under the definition's own key.
    pub(super) fn meshes(&mut self) -> Vec<(String, Vec<ModelPart>)> {
        let default = self.leaves(None, &ItemContext::default());
        let mut combinations = self.root.combinations();
        if combinations.len() > MAX_COMBINATIONS {
            tracing::warn!(
                "{}: over {MAX_COMBINATIONS} item-model combinations; baking the first",
                self.name
            );
            combinations.truncate(MAX_COMBINATIONS);
        }
        self.keys.insert(default, self.name.clone());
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

    /// The mesh `stack` draws with in `context`, and its display model; none
    /// when it reaches no leaf, so draws nothing.
    pub fn resolve(&self, stack: &ItemStackData, context: &ItemContext) -> Option<ResolvedItem> {
        let leaves = self.leaves(Some(stack), context);
        let first = *leaves.first()?;
        let special = leaves.iter().any(|&leaf| self.specials[leaf]);
        Some(ResolvedItem {
            model: (!special)
                .then(|| self.keys.get(&leaves))
                .flatten()
                .unwrap_or(&self.name)
                .clone(),
            display: Some(self.parts[first].path.clone()),
            special,
        })
    }

    /// The parts drawn behind and in front of the selected stack by the
    /// `on_true` of the tree's `bundle/has_selected_item` condition, split
    /// around its `bundle/selected_item` (vanilla
    /// `BundleSelectedItemSpecialRenderer`).
    // TODO: an `on_true` without `bundle/selected_item` draws in vanilla.
    pub(super) fn selected_bundle_layers(&self) -> Option<[Vec<ModelPart>; 2]> {
        let on_true = self.root.bundle_selection()?;
        let children = match on_true {
            Node::Composite(children) => children.as_slice(),
            node => std::slice::from_ref(node),
        };
        let split = children
            .iter()
            .position(|child| matches!(child, Node::SelectedItem))?;
        let mut layers = [Vec::new(), Vec::new()];
        for (i, child) in children.iter().enumerate() {
            let mut leaves = Vec::new();
            child.collect(None, &ItemContext::default(), &mut leaves);
            let side = &mut layers[usize::from(i > split)];
            side.extend(leaves.into_iter().map(|leaf| self.parts[leaf].clone()));
        }
        Some(layers)
    }
}

fn required<'a>(node: &'a serde_json::Value, key: &str) -> Result<&'a serde_json::Value, String> {
    node.get(key).ok_or_else(|| format!("no `{key}`"))
}

fn string<'a>(node: &'a serde_json::Value, key: &str) -> Result<&'a str, String> {
    required(node, key)?
        .as_str()
        .ok_or_else(|| format!("a non-string `{key}`"))
}

fn array<'a>(node: &'a serde_json::Value, key: &str) -> Result<&'a [serde_json::Value], String> {
    required(node, key)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("a non-list `{key}`"))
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
                let value = property.get(stack, context) * scale;
                range_branch(entries, fallback, value).collect(stack, context, out);
            }
            Self::SelectedItem | Self::Empty => {}
        }
    }

    /// The node's children: a composite's parts, a condition's branches, or
    /// a select's or range's cases then fallback.
    fn branches(&self) -> Vec<&Node> {
        match self {
            Self::Composite(children) => children.iter().collect(),
            Self::Condition {
                on_true, on_false, ..
            } => vec![on_false, on_true],
            Self::Select {
                cases, fallback, ..
            } => cases
                .iter()
                .map(|(_, node)| node)
                .chain([&**fallback])
                .collect(),
            Self::Range {
                entries, fallback, ..
            } => entries
                .iter()
                .map(|(_, node)| node)
                .chain([&**fallback])
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The children a stack can reach: a property that reads the same for
    /// every stack reaches one branch.
    fn reachable(&self) -> Vec<&Node> {
        match self {
            Self::Condition {
                property: Condition::BundleHasSelectedItem | Condition::Unsupported,
                on_false,
                ..
            } => vec![on_false],
            Self::Select {
                property: Select::UnsupportedId | Select::UnsupportedComponent | Select::Unsupported,
                fallback,
                ..
            } => vec![fallback],
            Self::Range {
                property: Range::Unsupported,
                scale,
                entries,
                fallback,
            } => vec![range_branch(entries, fallback, 0.0 * scale)],
            _ => self.branches(),
        }
    }

    /// Every distinct leaf combination the subtree can reach, at most one
    /// past `MAX_COMBINATIONS`.
    fn combinations(&self) -> Vec<Vec<usize>> {
        match self {
            Self::Model(leaf) | Self::Special(leaf) => vec![vec![*leaf]],
            Self::Composite(children) => children.iter().fold(vec![Vec::new()], |acc, child| {
                let child = child.combinations();
                distinct(acc.iter().flat_map(|prefix| {
                    child
                        .iter()
                        .map(move |suffix| prefix.iter().chain(suffix).copied().collect())
                }))
            }),
            Self::SelectedItem | Self::Empty => vec![Vec::new()],
            _ => distinct(self.reachable().into_iter().flat_map(Self::combinations)),
        }
    }

    /// The `on_true` of the first `bundle/has_selected_item` condition.
    fn bundle_selection(&self) -> Option<&Node> {
        if let Self::Condition {
            property: Condition::BundleHasSelectedItem,
            on_true,
            ..
        } = self
        {
            return Some(on_true);
        }
        self.branches().into_iter().find_map(Self::bundle_selection)
    }
}

/// The first `MAX_COMBINATIONS + 1` distinct combinations of `all`.
fn distinct(all: impl Iterator<Item = Vec<usize>>) -> Vec<Vec<usize>> {
    let mut seen = HashSet::new();
    all.filter(|leaves| seen.insert(leaves.clone()))
        .take(MAX_COMBINATIONS + 1)
        .collect()
}

/// Vanilla `RangeSelectItemModel.lastIndexLessOrEqual`: the last entry at
/// or below `value`, or the fallback.
fn range_branch<'a>(entries: &'a [(f32, Node)], fallback: &'a Node, value: f32) -> &'a Node {
    (!value.is_nan())
        .then(|| {
            entries
                .iter()
                .rev()
                .find(|(threshold, _)| *threshold <= value)
        })
        .flatten()
        .map_or(fallback, |(_, node)| node)
}

/// Vanilla `Mth.clamp(float)`, which never panics.
fn clamp(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

/// The key of a special mesh whose item also has flat leaves under its name.
pub(super) fn special_mesh_key(name: &str) -> String {
    format!("{name}#special")
}

/// `SpecialModelRenderers`' types.
const SPECIAL_MODELS: &[&str] = &[
    "bell",
    "banner",
    "book",
    "conduit",
    "chest",
    "copper_golem_statue",
    "head",
    "player_head",
    "shulker_box",
    "shield",
    "trident",
    "decorated_pot",
    "end_cube",
];

/// A node's optional `key` as `read` decodes it, or `default` for none.
fn optional<T>(
    node: &serde_json::Value,
    key: &str,
    default: T,
    read: impl Fn(&serde_json::Value) -> Option<T>,
) -> Result<T, String> {
    node.get(key).map_or(Ok(default), |value| {
        read(value).ok_or_else(|| format!("a malformed `{key}`"))
    })
}

fn number(node: &serde_json::Value, key: &str, default: f32) -> Result<f32, String> {
    optional(node, key, default, |value| {
        value.as_f64().map(|value| value as f32)
    })
}

fn flag(node: &serde_json::Value, key: &str, default: bool) -> Result<bool, String> {
    optional(node, key, default, serde_json::Value::as_bool)
}

/// A `custom_model_data` `index` (`ExtraCodecs.NON_NEGATIVE_INT`), 0 for
/// none. `Codec.INT` reads any number, cut to an int.
fn index(node: &serde_json::Value) -> Result<usize, String> {
    usize::try_from(number(node, "index", 0.0)? as i32).map_err(|_| "a negative `index`".to_owned())
}

/// `property`, which Pomme doesn't read yet, once its codec's required
/// `key` is there.
fn unread<T>(node: &serde_json::Value, key: &str, property: T) -> Result<T, String> {
    required(node, key).map(|_| property)
}

/// A node's `component`.
fn component(node: &serde_json::Value) -> Result<DataComponentKind, String> {
    let name = string(node, "component")?;
    name.parse()
        .map_err(|()| format!("unknown component `{name}`"))
}

/// A node's `property`, which must name one of `known`.
fn property<'a>(node: &'a serde_json::Value, known: &[&str]) -> Result<&'a str, String> {
    let property = node_property(node).ok_or("no `property`")?;
    known
        .contains(&property)
        .then_some(property)
        .ok_or_else(|| format!("unknown property `{property}`"))
}

impl Condition {
    /// `ConditionalItemModelProperties`.
    const KNOWN: &[&str] = &[
        "custom_model_data",
        "using_item",
        "broken",
        "damaged",
        "fishing_rod/cast",
        "has_component",
        "bundle/has_selected_item",
        "selected",
        "carried",
        "extended_view",
        "keybind_down",
        "view_entity",
        "component",
    ];

    fn parse(node: &serde_json::Value) -> Result<Self, String> {
        Ok(match property(node, Self::KNOWN)? {
            "using_item" => Self::UsingItem,
            "broken" => Self::Broken,
            "damaged" => Self::Damaged,
            "has_component" => Self::HasComponent {
                kind: component(node)?,
                ignore_default: flag(node, "ignore_default", false)?,
            },
            "custom_model_data" => Self::CustomModelData(index(node)?),
            "selected" => Self::Selected,
            "bundle/has_selected_item" => Self::BundleHasSelectedItem,
            "keybind_down" => unread(node, "keybind", Self::Unsupported)?,
            "component" => unread(node, "predicate", Self::Unsupported)?,
            _ => Self::Unsupported,
        })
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
            // `hasNonDefault` is whether the patch names it, set or removed.
            Self::HasComponent {
                kind,
                ignore_default: true,
            } => stack.component_patch.has(*kind),
            Self::HasComponent { kind, .. } => stack.has_component(*kind),
            Self::CustomModelData(i) => stack
                .component::<CustomModelData>()
                .is_some_and(|data| data.flags.get(*i) == Some(&true)),
            Self::Selected => holder.is_some_and(|h| h.selected),
            Self::BundleHasSelectedItem | Self::Unsupported => false,
        }
    }
}

impl Select {
    /// `SelectItemModelProperties`.
    const KNOWN: &[&str] = &[
        "custom_model_data",
        "main_hand",
        "charge_type",
        "trim_material",
        "block_state",
        "display_context",
        "local_time",
        "context_entity_type",
        "context_dimension",
        "component",
    ];

    fn parse(node: &serde_json::Value) -> Result<Self, String> {
        Ok(match property(node, Self::KNOWN)? {
            "display_context" => Self::DisplayContext,
            "charge_type" => Self::Charge,
            "block_state" => Self::BlockState(string(node, "block_state_property")?.to_owned()),
            "custom_model_data" => Self::CustomModelData(index(node)?),
            "main_hand" => Self::MainHand,
            "trim_material" | "context_entity_type" | "context_dimension" => Self::UnsupportedId,
            "local_time" => unread(node, "pattern", Self::Unsupported)?,
            // TODO: transient components, which this codec refuses.
            "component" => component(node).map(|_| Self::UnsupportedComponent)?,
            _ => Self::Unsupported,
        })
    }

    /// A case's `when` as the property's values read, or why it doesn't
    /// decode as one.
    fn when(&self, value: &serde_json::Value) -> Result<String, String> {
        if let Self::UnsupportedComponent = self {
            // TODO: compare the values the component's codec decodes, so
            // `1` and `1.0` are one case and a list is one value.
            return Ok(value.to_string());
        }
        let when = value.as_str().ok_or("a non-string `when`")?;
        let named = |names: &[&str]| {
            names
                .contains(&when)
                .then(|| when.to_owned())
                .ok_or_else(|| format!("`{when}` isn't a case of its property"))
        };
        match self {
            Self::DisplayContext => {
                let names: Vec<_> = DisplayContext::ALL.iter().map(|c| c.name()).collect();
                named(&names)
            }
            Self::Charge => named(&["none", "arrow", "rocket"]),
            Self::MainHand => named(&["left", "right"]),
            Self::UnsupportedId => Ok(strip_mc_prefix(when).to_owned()),
            _ => Ok(when.to_owned()),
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
            Self::UnsupportedId | Self::UnsupportedComponent | Self::Unsupported => None,
        }
    }
}

impl Range {
    /// `RangeSelectItemModelProperties`.
    const KNOWN: &[&str] = &[
        "custom_model_data",
        "bundle/fullness",
        "damage",
        "cooldown",
        "time",
        "compass",
        "crossbow/pull",
        "use_cycle",
        "use_duration",
        "count",
    ];

    fn parse(node: &serde_json::Value) -> Result<Self, String> {
        Ok(match property(node, Self::KNOWN)? {
            "use_duration" => Self::UseDuration {
                remaining: flag(node, "remaining", false)?,
            },
            "use_cycle" => match number(node, "period", 1.0)? {
                period if period > 0.0 => Self::UseCycle(period),
                _ => return Err("a `period` that isn't positive".to_owned()),
            },
            "damage" => Self::Damage {
                normalize: flag(node, "normalize", true)?,
            },
            "count" => Self::Count {
                normalize: flag(node, "normalize", true)?,
            },
            "custom_model_data" => Self::CustomModelData(index(node)?),
            "time" => unread(node, "source", Self::Unsupported)?,
            "compass" => unread(node, "target", Self::Unsupported)?,
            _ => Self::Unsupported,
        })
    }

    fn get(&self, stack: Option<&ItemStackData>, context: &ItemContext) -> f32 {
        let using = context.holder.and_then(|h| h.using);
        let Some(stack) = stack else {
            return 0.0;
        };
        let scaled = |value: f32, max: f32, normalize: bool| {
            if normalize {
                clamp(value / max, 0.0, 1.0)
            } else {
                clamp(value, 0.0, max)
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
            // `getDamageValue` and `getMaxDamage`, which read the components
            // whether or not the stack is unbreakable.
            Self::Damage { normalize } => {
                let max = stack.component::<MaxDamage>().map_or(0, |m| m.amount);
                let damage = stack.component::<Damage>().map_or(0, |d| d.amount);
                let damage = damage.max(0).min(max);
                scaled(damage as f32, max as f32, *normalize)
            }
            Self::Count { normalize } => {
                let max = stack.component::<MaxStackSize>().map_or(1, |m| m.count);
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

#[cfg(test)]
mod tests {
    use pomme_item::components::Unbreakable;
    use serde_json::json;

    use super::*;

    fn tree(model: serde_json::Value) -> ItemModelTree {
        let mut tree = ItemModelTree::parse("item", &json!({ "model": model })).unwrap();
        tree.meshes();
        tree
    }

    fn model(path: &str) -> serde_json::Value {
        json!({"type": "minecraft:model", "model": path})
    }

    /// The model `stack` is placed by in `context`.
    fn display(tree: &ItemModelTree, stack: &ItemStackData, context: &ItemContext) -> String {
        tree.resolve(stack, context).unwrap().display.unwrap()
    }

    fn stack(kind: ItemKind) -> ItemStackData {
        ItemStackData::new(kind, 1)
    }

    fn gui() -> ItemContext {
        ItemContext::new(DisplayContext::Gui, None)
    }

    /// A bow's pull: the last threshold at or below the scaled use time.
    #[test]
    fn a_range_takes_the_last_threshold_reached() {
        let bow = tree(json!({
            "type": "range_dispatch",
            "property": "use_duration",
            "scale": 0.05,
            "entries": [
                {"threshold": 0.9, "model": model("item/bow_pulling_2")},
                {"threshold": 0.65, "model": model("item/bow_pulling_1")}
            ],
            "fallback": model("item/bow_pulling_0")
        }));
        let drawn = |ticks| {
            let using = ItemUse {
                duration: 72000,
                remaining: 72000 - ticks,
            };
            let holder = ItemHolder {
                using: Some(using),
                ..ItemHolder::RIGHT_HANDED
            };
            let context = ItemContext::new(DisplayContext::FirstPersonRightHand, Some(holder));
            display(&bow, &stack(ItemKind::Bow), &context)
        };
        assert_eq!(drawn(0), "item/bow_pulling_0");
        assert_eq!(drawn(13), "item/bow_pulling_1");
        assert_eq!(drawn(18), "item/bow_pulling_2");
        assert_eq!(drawn(400), "item/bow_pulling_2");
    }

    /// `when` lists share a case, and a select without a fallback draws the
    /// missing model.
    #[test]
    fn a_select_matches_its_cases_or_draws_the_missing_model() {
        let picker = tree(json!({
            "type": "select",
            "property": "display_context",
            "cases": [
                {"when": ["gui", "head"], "model": model("item/flat")},
                {"when": "fixed", "model": model("item/framed")}
            ]
        }));
        let at = |context| {
            display(
                &picker,
                &stack(ItemKind::Stick),
                &ItemContext::new(context, None),
            )
        };
        assert_eq!(at(DisplayContext::Gui), "item/flat");
        assert_eq!(at(DisplayContext::Head), "item/flat");
        assert_eq!(at(DisplayContext::Fixed), "item/framed");
        assert_eq!(at(DisplayContext::Ground), MISSING_MODEL);
    }

    #[test]
    fn a_definition_that_doesnt_decode_is_rejected() {
        let parse = |model| ItemModelTree::parse("item", &json!({ "model": model }));
        assert!(parse(json!({"type": "nope"})).is_err());
        assert!(parse(json!({"type": "condition", "property": "nope"})).is_err());
        let missing_branch =
            json!({"type": "condition", "property": "broken", "on_true": model("a")});
        assert!(parse(missing_branch).is_err());
        let bad_case = json!({
            "type": "select",
            "property": "main_hand",
            "cases": [{"when": "middle", "model": model("a")}]
        });
        assert!(parse(bad_case).is_err());
        let unknown_component = json!({
            "type": "condition",
            "property": "has_component",
            "component": "pomme:nope",
            "on_true": model("a"),
            "on_false": model("b")
        });
        assert!(parse(unknown_component).is_err());
        // A known property Pomme doesn't read yet still decodes.
        let unread = json!({"type": "condition", "property": "carried", "on_true": model("a"), "on_false": model("b")});
        assert!(parse(unread).is_ok());
        let select =
            |cases| parse(json!({"type": "select", "property": "display_context", "cases": cases}));
        let case = |when| json!({"when": when, "model": model("a")});
        assert!(select(json!([case(json!("gui")), case(json!(["fixed", "gui"]))])).is_err());
        assert!(select(json!([])).is_err());
        assert!(select(json!([case(json!([]))])).is_err());
        let special =
            |ty| parse(json!({"type": "special", "base": "item/a", "model": {"type": ty}}));
        assert!(special("minecraft:shield").is_ok());
        assert!(special("minecraft:nope").is_err());
        let cycle = |period| {
            parse(
                json!({"type": "range_dispatch", "property": "use_cycle", "period": period, "entries": []}),
            )
        };
        assert!(cycle(json!(0.5)).is_ok());
        assert!(cycle(json!(0)).is_err());
        let data = |index| {
            parse(
                json!({"type": "range_dispatch", "property": "custom_model_data", "index": index, "entries": []}),
            )
        };
        assert!(data(json!(-1)).is_err());
        assert!(data(json!(1.0)).is_ok());
        let normalize = json!({"type": "range_dispatch", "property": "damage", "normalize": "false", "entries": []});
        assert!(parse(normalize).is_err());
        let component = |name| {
            parse(
                json!({"type": "select", "property": "component", "component": name, "cases": [case(json!(3))]}),
            )
        };
        assert!(component("minecraft:damage").is_ok());
        assert!(component("nope").is_err());
        let local_time = json!({"type": "select", "property": "local_time", "pattern": "HH", "cases": [case(json!(5))]});
        assert!(parse(local_time).is_err());
        let needs =
            json!({"type": "select", "property": "local_time", "cases": [case(json!("x"))]});
        assert!(parse(needs).is_err());
    }

    /// Negative damage values from the server clamp as `getDamageValue` and
    /// `Mth.clamp` do, to 0, rather than panicking.
    #[test]
    fn negative_damage_values_clamp_to_zero() {
        let worn = tree(json!({
            "type": "range_dispatch",
            "property": "damage",
            "normalize": false,
            "entries": [
                {"threshold": -1, "model": model("item/below")},
                {"threshold": 0, "model": model("item/zero")}
            ]
        }));
        let hoe = stack(ItemKind::DiamondHoe).with(&MaxDamage { amount: -1 });
        assert_eq!(display(&worn, &hoe, &gui()), "item/zero");
        let hoe = hoe.with(&Damage { amount: -5 });
        assert_eq!(display(&worn, &hoe, &gui()), "item/zero");
    }

    /// A property that reads the same for every stack bakes only the branch
    /// it reads.
    #[test]
    fn unreachable_branches_bake_nothing() {
        let mut trimmed = ItemModelTree::parse(
            "helmet",
            &json!({"model": {
                "type": "select",
                "property": "trim_material",
                "cases": [{"when": "minecraft:quartz", "model": model("item/helmet_quartz_trim")}],
                "fallback": model("item/helmet")
            }}),
        )
        .unwrap();
        let meshes = trimmed.meshes();
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].1[0].path, "item/helmet");
    }

    /// `ignore_default` asks whether the stack's patch names the component,
    /// removing it included.
    #[test]
    fn has_component_can_ignore_defaults() {
        let check = |ignore_default| {
            tree(json!({
                "type": "condition",
                "property": "has_component",
                "component": "minecraft:max_stack_size",
                "ignore_default": ignore_default,
                "on_true": model("item/has"),
                "on_false": model("item/hasnt")
            }))
        };
        let apple = stack(ItemKind::Apple);
        let removed = apple.clone().without::<MaxStackSize>();
        assert_eq!(display(&check(false), &apple, &gui()), "item/has");
        assert_eq!(display(&check(true), &apple, &gui()), "item/hasnt");
        assert_eq!(display(&check(true), &removed, &gui()), "item/has");
    }

    /// `damage` reads the components even on an unbreakable stack.
    #[test]
    fn damage_ignores_unbreakable() {
        let worn = tree(json!({
            "type": "range_dispatch",
            "property": "damage",
            "normalize": false,
            "entries": [{"threshold": 5, "model": model("item/worn")}],
            "fallback": model("item/new")
        }));
        let hoe = stack(ItemKind::DiamondHoe)
            .with(&Damage { amount: 5 })
            .with(&Unbreakable);
        assert_eq!(display(&worn, &hoe, &gui()), "item/worn");
    }

    /// Each combination has its own mesh, identical leaves share one, and a
    /// stack reaching no leaf draws nothing.
    #[test]
    fn combinations_key_their_own_meshes() {
        let mut keyed = ItemModelTree::parse(
            "thing",
            &json!({"model": {
                "type": "condition",
                "property": "selected",
                "on_false": model("item/a"),
                "on_true": {"type": "composite", "models": [model("item/a"), model("item/b")]}
            }}),
        )
        .unwrap();
        let meshes = keyed.meshes();
        assert_eq!(meshes.len(), 2);
        assert_eq!(keyed.parts().len(), 2);
        let selected = ItemHolder {
            selected: true,
            ..ItemHolder::RIGHT_HANDED
        };
        let resolve = |holder| {
            keyed
                .resolve(
                    &stack(ItemKind::Stick),
                    &ItemContext::new(DisplayContext::Gui, holder),
                )
                .unwrap()
                .model
        };
        assert_eq!(resolve(None), "thing");
        assert_eq!(resolve(Some(selected)), "thing#1");

        let empty = tree(json!({"type": "empty"}));
        assert!(empty.resolve(&stack(ItemKind::Stick), &gui()).is_none());
    }

    #[test]
    fn display_contexts_come_from_their_ids() {
        assert_eq!(
            DisplayContext::from_id(4),
            DisplayContext::FirstPersonRightHand
        );
        assert_eq!(DisplayContext::from_id(9), DisplayContext::OnShelf);
        assert_eq!(DisplayContext::from_id(10), DisplayContext::None);
    }
}
