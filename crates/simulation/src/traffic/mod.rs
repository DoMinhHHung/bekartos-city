//! Deterministic authoritative traffic core.
pub mod route;
pub mod signals;
pub mod sim;
pub mod topology;
pub use route::{
    Route, RouteEdge, RouteEdgeId, RouteError, RouteGraph, RouteGraphError, RouteNodeId,
    RoutingPolicy, VehicleAccessMask,
};
pub use signals::{
    Arm, ArmId, IncidentEdge, JunctionControl, JunctionRoadKind, SignalAspect, SignalController,
    SignalError, SignalStage, SignalTiming, build_phases, classify_junction, detect_arms,
    merge_gap_clear,
};
pub use sim::{
    DespawnReason, EdgeEndControl, LightDecision, MAX_TRAFFIC_VEHICLES, SpawnError, TickRate,
    TrafficSim, TrafficVehicle, VehicleClass, VehicleId, YieldState,
};
pub use topology::{
    TopologyAdapterError, authoritative_topology_plan, build_route_graph, build_route_render_paths,
    route_edge_id_for_source,
    route_node_id_for_point,
};
