//! Deterministic, access-aware routing over a revision-stamped directed graph.
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

pub const MAX_ROUTE_GRAPH_EDGES: usize = 16_384;
pub const MAX_ROUTE_EDGES: usize = 256;
pub const DEFAULT_MAX_SEARCH_EXPANSIONS: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RouteNodeId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RouteEdgeId(pub u64);

/// Bit mask copied from the authoritative profile's access policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VehicleAccessMask(pub u8);
impl VehicleAccessMask {
    pub const PRIVATE: Self = Self(1 << 0);
    pub const SERVICE: Self = Self(1 << 1);
    pub const BUS: Self = Self(1 << 2);
    pub const DELIVERY: Self = Self(1 << 3);
    pub const ALL: Self = Self(0x0f);
    pub const NONE: Self = Self(0);
    pub const fn allows(self, required: Self) -> bool {
        self.0 & required.0 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteEdge {
    pub id: RouteEdgeId,
    pub segment_id: u64,
    pub topology_edge_id: u64,
    pub reverse: bool,
    pub source_start: u32,
    pub source_end: u32,
    pub from: RouteNodeId,
    pub to: RouteNodeId,
    pub length_mm: u32,
    pub speed_mmps: u32,
    pub access: VehicleAccessMask,
}
impl RouteEdge {
    pub fn travel_time_ms(&self) -> u64 {
        (u64::from(self.length_mm) * 1_000 / u64::from(self.speed_mmps.max(1))).max(1)
    }
}

/// Physical motor-lane layout attached to one directed route edge.
/// Lane 0 is curb-most on the vehicle's right-hand side of travel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouteLaneProfile {
    pub lane_count: u8,
    pub opposing_lane_count: u8,
    pub lane_width_mm: u32,
}

impl RouteLaneProfile {
    pub const DEFAULT: Self = Self {
        lane_count: 1,
        opposing_lane_count: 0,
        lane_width_mm: 3_000,
    };

    pub fn new(lane_count: u8, opposing_lane_count: u8, lane_width_mm: u32) -> Option<Self> {
        let profile = Self {
            lane_count,
            opposing_lane_count,
            lane_width_mm,
        };
        profile.is_valid().then_some(profile)
    }

    fn is_valid(self) -> bool {
        (1..=8).contains(&self.lane_count)
            && self.opposing_lane_count <= 8
            && (500..=10_000).contains(&self.lane_width_mm)
    }

    /// Signed distance from centerline along this direction's right-hand normal.
    pub fn lateral_offset_mm(self, lane_index: u8) -> Option<i64> {
        if !self.is_valid() || lane_index >= self.lane_count {
            return None;
        }
        let width = i64::from(self.lane_width_mm);
        let total_lanes = i64::from(self.lane_count) + i64::from(self.opposing_lane_count);
        let half_total_width = total_lanes.checked_mul(width)? / 2;
        let lane_center = i64::from(lane_index)
            .checked_mul(width)?
            .checked_add(width / 2)?;
        half_total_width.checked_sub(lane_center)
    }
}

impl Default for RouteLaneProfile {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoutingPolicy {
    pub allow_u_turns: bool,
    pub junction_penalty_ms: u32,
    pub max_expansions: usize,
}
impl Default for RoutingPolicy {
    fn default() -> Self {
        Self {
            allow_u_turns: false,
            junction_penalty_ms: 0,
            max_expansions: DEFAULT_MAX_SEARCH_EXPANSIONS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteGraphError {
    TooManyEdges,
    DuplicateEdge(RouteEdgeId),
    ZeroLength(RouteEdgeId),
    ZeroSpeed(RouteEdgeId),
    SelfLoop(RouteEdgeId),
    InvalidAccessMask(RouteEdgeId),
    InvalidLaneProfile(RouteEdgeId),
    LaneProfileForUnknownEdge(RouteEdgeId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteError {
    SameNode,
    UnknownNode(RouteNodeId),
    NoRoute,
    SearchBoundExceeded,
    RouteTooLong,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub revision: u64,
    pub from: RouteNodeId,
    pub to: RouteNodeId,
    pub edges: Vec<RouteEdgeId>,
    pub cost_ms: u64,
}

#[derive(Clone, Debug)]
pub struct RouteGraph {
    revision: u64,
    policy: RoutingPolicy,
    edges: Vec<RouteEdge>,
    index: BTreeMap<RouteEdgeId, usize>,
    outgoing: BTreeMap<RouteNodeId, Vec<usize>>,
    nodes: BTreeSet<RouteNodeId>,
    lane_profiles: BTreeMap<RouteEdgeId, RouteLaneProfile>,
}
impl RouteGraph {
    pub fn new(
        revision: u64,
        edges: Vec<RouteEdge>,
        policy: RoutingPolicy,
    ) -> Result<Self, RouteGraphError> {
        Self::new_with_lane_profiles(revision, edges, policy, BTreeMap::new())
    }

    pub fn new_with_lane_profiles(
        revision: u64,
        mut edges: Vec<RouteEdge>,
        policy: RoutingPolicy,
        lane_profiles: BTreeMap<RouteEdgeId, RouteLaneProfile>,
    ) -> Result<Self, RouteGraphError> {
        if edges.len() > MAX_ROUTE_GRAPH_EDGES {
            return Err(RouteGraphError::TooManyEdges);
        }
        edges.sort_by_key(|edge| edge.id);
        let mut index = BTreeMap::new();
        let mut outgoing: BTreeMap<RouteNodeId, Vec<usize>> = BTreeMap::new();
        let mut nodes = BTreeSet::new();
        for (position, edge) in edges.iter().enumerate() {
            if edge.length_mm == 0 {
                return Err(RouteGraphError::ZeroLength(edge.id));
            }
            if edge.speed_mmps == 0 {
                return Err(RouteGraphError::ZeroSpeed(edge.id));
            }
            if edge.from == edge.to {
                return Err(RouteGraphError::SelfLoop(edge.id));
            }
            if edge.access.0 & !VehicleAccessMask::ALL.0 != 0 {
                return Err(RouteGraphError::InvalidAccessMask(edge.id));
            }
            if index.insert(edge.id, position).is_some() {
                return Err(RouteGraphError::DuplicateEdge(edge.id));
            }
            outgoing.entry(edge.from).or_default().push(position);
            nodes.insert(edge.from);
            nodes.insert(edge.to);
        }
        for edge_id in lane_profiles.keys() {
            if !index.contains_key(edge_id) {
                return Err(RouteGraphError::LaneProfileForUnknownEdge(*edge_id));
            }
        }
        let mut stored_lane_profiles = BTreeMap::new();
        for edge in &edges {
            let profile = lane_profiles.get(&edge.id).copied().unwrap_or_default();
            if !profile.is_valid() {
                return Err(RouteGraphError::InvalidLaneProfile(edge.id));
            }
            stored_lane_profiles.insert(edge.id, profile);
        }
        Ok(Self {
            revision,
            policy,
            edges,
            index,
            outgoing,
            nodes,
            lane_profiles: stored_lane_profiles,
        })
    }
    pub const fn revision(&self) -> u64 {
        self.revision
    }
    pub const fn policy(&self) -> RoutingPolicy {
        self.policy
    }
    pub fn edges(&self) -> &[RouteEdge] {
        &self.edges
    }
    pub fn edge(&self, id: RouteEdgeId) -> Option<&RouteEdge> {
        self.index.get(&id).map(|i| &self.edges[*i])
    }
    pub fn lane_profile(&self, id: RouteEdgeId) -> Option<&RouteLaneProfile> {
        self.lane_profiles.get(&id)
    }
    pub fn has_node(&self, node: RouteNodeId) -> bool {
        self.nodes.contains(&node)
    }
    pub fn outgoing(&self, node: RouteNodeId) -> impl Iterator<Item = &RouteEdge> {
        self.outgoing
            .get(&node)
            .into_iter()
            .flatten()
            .map(|i| &self.edges[*i])
    }
    fn is_u_turn(first: &RouteEdge, next: &RouteEdge) -> bool {
        first.topology_edge_id == next.topology_edge_id && first.reverse != next.reverse
    }
    pub fn is_traversable(&self, edges: &[RouteEdgeId]) -> bool {
        let Some(first_id) = edges.first() else {
            return false;
        };
        let Some(mut previous) = self.edge(*first_id) else {
            return false;
        };
        for id in &edges[1..] {
            let Some(next) = self.edge(*id) else {
                return false;
            };
            if next.from != previous.to
                || (!self.policy.allow_u_turns && Self::is_u_turn(previous, next))
            {
                return false;
            }
            previous = next;
        }
        true
    }
    /// Validates both route endpoints, not merely the interior edge chain.
    pub fn route_is_current(&self, route: &Route) -> bool {
        if route.revision != self.revision || route.edges.is_empty() {
            return false;
        }
        let Some(first) = self.edge(route.edges[0]) else {
            return false;
        };
        let Some(last) = self.edge(*route.edges.last().unwrap()) else {
            return false;
        };
        first.from == route.from && last.to == route.to && self.is_traversable(&route.edges)
    }
    pub fn route_is_current_for(&self, route: &Route, access: VehicleAccessMask) -> bool {
        self.route_is_current(route)
            && route.edges.iter().all(|id| {
                self.edge(*id)
                    .is_some_and(|edge| edge.access.allows(access))
            })
    }
    pub fn shortest_route(&self, from: RouteNodeId, to: RouteNodeId) -> Result<Route, RouteError> {
        self.shortest_route_for(from, to, VehicleAccessMask::ALL)
    }
    pub fn shortest_route_for(
        &self,
        from: RouteNodeId,
        to: RouteNodeId,
        access: VehicleAccessMask,
    ) -> Result<Route, RouteError> {
        if from == to {
            return Err(RouteError::SameNode);
        }
        for node in [from, to] {
            if !self.has_node(node) {
                return Err(RouteError::UnknownNode(node));
            }
        }
        let mut distance = vec![u64::MAX; self.edges.len()];
        let mut previous = vec![usize::MAX; self.edges.len()];
        let mut settled = vec![false; self.edges.len()];
        let mut heap = BinaryHeap::new();
        if let Some(starts) = self.outgoing.get(&from) {
            for &idx in starts {
                let edge = &self.edges[idx];
                if !edge.access.allows(access) {
                    continue;
                }
                let cost = edge.travel_time_ms();
                distance[idx] = cost;
                heap.push(Reverse((cost, edge.id, idx)));
            }
        }
        let mut expansions = 0usize;
        while let Some(Reverse((cost, _, current))) = heap.pop() {
            if settled[current] || cost != distance[current] {
                continue;
            }
            settled[current] = true;
            expansions = expansions.saturating_add(1);
            if expansions > self.policy.max_expansions {
                return Err(RouteError::SearchBoundExceeded);
            }
            let edge = &self.edges[current];
            if edge.to == to {
                return self.reconstruct(from, to, current, &previous, cost);
            }
            if let Some(next_indices) = self.outgoing.get(&edge.to) {
                for &candidate in next_indices {
                    if settled[candidate] {
                        continue;
                    }
                    let next = &self.edges[candidate];
                    if !next.access.allows(access)
                        || (!self.policy.allow_u_turns && Self::is_u_turn(edge, next))
                    {
                        continue;
                    }
                    let next_cost = cost
                        .saturating_add(next.travel_time_ms())
                        .saturating_add(u64::from(self.policy.junction_penalty_ms));
                    // Sorted IDs + heap key provide deterministic first-wins ties.
                    if next_cost < distance[candidate] {
                        distance[candidate] = next_cost;
                        previous[candidate] = current;
                        heap.push(Reverse((next_cost, next.id, candidate)));
                    }
                }
            }
        }
        Err(RouteError::NoRoute)
    }
    fn reconstruct(
        &self,
        from: RouteNodeId,
        to: RouteNodeId,
        last: usize,
        previous: &[usize],
        cost_ms: u64,
    ) -> Result<Route, RouteError> {
        let mut reverse = Vec::new();
        let mut cursor = last;
        loop {
            reverse.push(self.edges[cursor].id);
            if reverse.len() > MAX_ROUTE_EDGES {
                return Err(RouteError::RouteTooLong);
            }
            let before = previous[cursor];
            if before == usize::MAX {
                break;
            }
            cursor = before;
        }
        reverse.reverse();
        Ok(Route {
            revision: self.revision,
            from,
            to,
            edges: reverse,
            cost_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edge(id: u64, topology: u64, from: u64, to: u64, access: u8) -> RouteEdge {
        RouteEdge {
            id: RouteEdgeId(id),
            segment_id: id,
            topology_edge_id: topology,
            reverse: false,
            source_start: 0,
            source_end: u32::MAX,
            from: RouteNodeId(from),
            to: RouteNodeId(to),
            length_mm: 10_000,
            speed_mmps: 10_000,
            access: VehicleAccessMask(access),
        }
    }
    #[test]
    fn lane_profile_offsets_are_direction_relative_and_bounded() {
        let profile = RouteLaneProfile::new(2, 2, 3_000).unwrap();
        assert_eq!(profile.lateral_offset_mm(0), Some(4_500));
        assert_eq!(profile.lateral_offset_mm(1), Some(1_500));
        assert_eq!(profile.lateral_offset_mm(2), None);
        assert!(RouteLaneProfile::new(0, 1, 3_000).is_none());
        assert!(RouteLaneProfile::new(9, 1, 3_000).is_none());
        assert!(RouteLaneProfile::new(1, 1, 0).is_none());
    }

    #[test]
    fn lane_profiles_are_stored_for_each_stable_route_edge() {
        let route_edge = edge(21, 21, 1, 2, VehicleAccessMask::ALL.0);
        let profile = RouteLaneProfile::new(3, 1, 3_500).unwrap();
        let graph = RouteGraph::new_with_lane_profiles(
            1,
            vec![route_edge],
            RoutingPolicy::default(),
            BTreeMap::from([(RouteEdgeId(21), profile)]),
        )
        .unwrap();
        assert_eq!(graph.lane_profile(RouteEdgeId(21)), Some(&profile));
        assert!(matches!(
            RouteGraph::new_with_lane_profiles(
                1,
                vec![edge(22, 22, 1, 2, VehicleAccessMask::ALL.0)],
                RoutingPolicy::default(),
                BTreeMap::from([(RouteEdgeId(21), profile)]),
            ),
            Err(RouteGraphError::LaneProfileForUnknownEdge(RouteEdgeId(21)))
        ));
    }

    #[test]
    fn route_endpoints_are_validated() {
        let g = RouteGraph::new(1, vec![edge(1, 1, 1, 2, 15)], RoutingPolicy::default()).unwrap();
        let mut route = g.shortest_route(RouteNodeId(1), RouteNodeId(2)).unwrap();
        assert!(g.route_is_current(&route));
        route.from = RouteNodeId(2);
        assert!(!g.route_is_current(&route));
        route.from = RouteNodeId(1);
        route.to = RouteNodeId(1);
        assert!(!g.route_is_current(&route));
    }
    #[test]
    fn access_rules_exclude_restricted_roads() {
        let g = RouteGraph::new(
            1,
            vec![edge(1, 1, 1, 2, VehicleAccessMask::BUS.0)],
            RoutingPolicy::default(),
        )
        .unwrap();
        assert!(
            g.shortest_route_for(RouteNodeId(1), RouteNodeId(2), VehicleAccessMask::BUS)
                .is_ok()
        );
        assert_eq!(
            g.shortest_route_for(RouteNodeId(1), RouteNodeId(2), VehicleAccessMask::PRIVATE),
            Err(RouteError::NoRoute)
        );
    }
    #[test]
    fn tie_breaking_is_stable_under_input_order() {
        let edges = vec![
            edge(10, 10, 1, 2, 15),
            edge(20, 20, 1, 3, 15),
            edge(30, 30, 2, 4, 15),
            edge(40, 40, 3, 4, 15),
        ];
        let a = RouteGraph::new(1, edges.clone(), RoutingPolicy::default()).unwrap();
        let mut reversed = edges;
        reversed.reverse();
        let b = RouteGraph::new(1, reversed, RoutingPolicy::default()).unwrap();
        assert_eq!(
            a.shortest_route(RouteNodeId(1), RouteNodeId(4)).unwrap(),
            b.shortest_route(RouteNodeId(1), RouteNodeId(4)).unwrap()
        );
    }
}
