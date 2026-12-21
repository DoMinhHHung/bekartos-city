//! Deterministic authoritative traffic core.
pub mod demand;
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
    RoadAccessPoint, TopologyAdapterError, authoritative_topology_plan, build_route_graph,
    build_route_graph_with_access_points, build_route_render_paths,
    build_route_render_paths_with_access_points, point_at_source_parameter,
    route_edge_id_for_source, route_node_id_for_point,
};
