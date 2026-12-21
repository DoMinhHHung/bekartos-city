//! Fixed-tick junction phases. The conservative default isolates every inbound arm.
pub const MAX_JUNCTION_INCIDENT_EDGES: usize = 32;
pub const MAX_SIGNAL_PHASES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArmId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JunctionRoadKind {
    Urban,
    HighwayMainline,
    HighwayRamp,
}
impl JunctionRoadKind {
    pub const fn is_highway(self) -> bool {
        !matches!(self, Self::Urban)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IncidentEdge {
    pub edge_key: u64,
    pub owner: u64,
    pub outward: (i64, i64),
    pub inbound: bool,
    pub outbound: bool,
    pub kind: JunctionRoadKind,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arm {
    pub id: ArmId,
    pub owner: u64,
    pub edge_keys: Vec<u64>,
    pub outward: (i64, i64),
    pub has_inbound: bool,
    pub has_outbound: bool,
    pub kind: JunctionRoadKind,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalError {
    TooManyIncidentEdges,
    ZeroDirection,
    NoPhases,
    TooManyPhases,
    ZeroTiming,
    CycleOverflow,
}

fn normalize(v: (i64, i64)) -> (i64, i64) {
    let mut a = v.0.unsigned_abs();
    let mut b = v.1.unsigned_abs();
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    let d = a.max(1) as i64;
    let x = v.0 / d;
    let y = v.1 / d;
    let max = x.unsigned_abs().max(y.unsigned_abs()).max(1);
    let scale = max.div_ceil(1_000_000_000) as i64;
    (x / scale, y / scale)
}
fn same_ray(a: (i64, i64), b: (i64, i64)) -> bool {
    let a = normalize(a);
    let b = normalize(b);
    let dot = i128::from(a.0) * i128::from(b.0) + i128::from(a.1) * i128::from(b.1);
    if dot <= 0 {
        return false;
    }
    let cross =
        (i128::from(a.0) * i128::from(b.1) - i128::from(a.1) * i128::from(b.0)).unsigned_abs();
    let aa = (i128::from(a.0) * i128::from(a.0) + i128::from(a.1) * i128::from(a.1)) as u128;
    let bb = (i128::from(b.0) * i128::from(b.0) + i128::from(b.1) * i128::from(b.1)) as u128;
    cross.saturating_mul(cross).saturating_mul(64) <= aa.saturating_mul(bb)
}
pub fn detect_arms(incident: &[IncidentEdge]) -> Result<Vec<Arm>, SignalError> {
    if incident.len() > MAX_JUNCTION_INCIDENT_EDGES {
        return Err(SignalError::TooManyIncidentEdges);
    }
    let mut edges = incident.to_vec();
    edges.sort_by_key(|e| (e.edge_key, e.owner));
    let mut arms: Vec<Arm> = Vec::new();
    for e in edges {
        if e.outward == (0, 0) {
            return Err(SignalError::ZeroDirection);
        }
        if let Some(a) = arms.iter_mut().find(|a| same_ray(a.outward, e.outward)) {
            a.edge_keys.push(e.edge_key);
            a.has_inbound |= e.inbound;
            a.has_outbound |= e.outbound;
            if e.kind == JunctionRoadKind::HighwayRamp || a.kind == JunctionRoadKind::HighwayRamp {
                a.kind = JunctionRoadKind::HighwayRamp;
            } else if e.kind == JunctionRoadKind::HighwayMainline
                || a.kind == JunctionRoadKind::HighwayMainline
            {
                a.kind = JunctionRoadKind::HighwayMainline;
            }
        } else {
            let id = ArmId(u32::try_from(arms.len()).map_err(|_| SignalError::TooManyPhases)?);
            arms.push(Arm {
                id,
                owner: e.owner,
                edge_keys: vec![e.edge_key],
                outward: normalize(e.outward),
                has_inbound: e.inbound,
                has_outbound: e.outbound,
                kind: e.kind,
            });
        }
    }
    Ok(arms)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JunctionControl {
    Uncontrolled,
    Signalized,
    HighwayPriority,
    RampTerminalYield,
}
pub fn classify_junction(arms: &[Arm]) -> JunctionControl {
    let has_mainline = arms
        .iter()
        .any(|arm| arm.kind == JunctionRoadKind::HighwayMainline);
    let has_ramp = arms
        .iter()
        .any(|arm| arm.kind == JunctionRoadKind::HighwayRamp);
    let has_urban = arms.iter().any(|arm| arm.kind == JunctionRoadKind::Urban);

    // A shallow-angle ramp may share a geometric ray with its mainline approach.
    // It remains a distinct logical inbound flow and must retain merge priority.
    if has_mainline && has_ramp && !has_urban {
        return JunctionControl::HighwayPriority;
    }
    if has_urban && has_ramp {
        return JunctionControl::RampTerminalYield;
    }
    if arms.len() < 3 {
        return JunctionControl::Uncontrolled;
    }

    let highway = arms.iter().filter(|arm| arm.kind.is_highway()).count();
    if highway == arms.len() {
        return JunctionControl::HighwayPriority;
    }
    if highway > 0 {
        return JunctionControl::RampTerminalYield;
    }
    let inbound = arms.iter().filter(|arm| arm.has_inbound).count();
    if inbound >= 2 {
        JunctionControl::Signalized
    } else {
        JunctionControl::Uncontrolled
    }
}
/// Conservative conflict policy: each inbound arm receives an exclusive phase.
/// Protected/permissive turning movements require a movement graph and are not inferred here.
pub fn build_phases(arms: &[Arm]) -> Result<Vec<Vec<ArmId>>, SignalError> {
    let mut ids: Vec<_> = arms
        .iter()
        .filter(|a| a.has_inbound)
        .map(|a| a.id)
        .collect();
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return Err(SignalError::NoPhases);
    }
    if ids.len() > MAX_SIGNAL_PHASES {
        return Err(SignalError::TooManyPhases);
    }
    Ok(ids.into_iter().map(|id| vec![id]).collect())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalAspect {
    Red,
    Amber,
    Green,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalStage {
    Green,
    Amber,
    AllRed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignalTiming {
    pub green_ticks: u32,
    pub amber_ticks: u32,
    pub all_red_ticks: u32,
}
impl SignalTiming {
    pub fn from_millis(green: u32, amber: u32, all_red: u32, hz: u32) -> Self {
        let cv = |ms: u32| {
            u32::try_from((u64::from(ms) * u64::from(hz)).div_ceil(1_000)).unwrap_or(u32::MAX)
        };
        Self {
            green_ticks: cv(green),
            amber_ticks: cv(amber),
            all_red_ticks: cv(all_red),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalController {
    phases: Vec<Vec<ArmId>>,
    timing: SignalTiming,
    block: u32,
    cycle: u32,
    offset: u32,
}
impl SignalController {
    pub fn new(
        phases: Vec<Vec<ArmId>>,
        timing: SignalTiming,
        offset: u32,
    ) -> Result<Self, SignalError> {
        if phases.is_empty() {
            return Err(SignalError::NoPhases);
        }
        if phases.len() > MAX_SIGNAL_PHASES {
            return Err(SignalError::TooManyPhases);
        }
        if timing.green_ticks == 0 || timing.amber_ticks == 0 || timing.all_red_ticks == 0 {
            return Err(SignalError::ZeroTiming);
        }
        let block = timing
            .green_ticks
            .checked_add(timing.amber_ticks)
            .and_then(|x| x.checked_add(timing.all_red_ticks))
            .ok_or(SignalError::CycleOverflow)?;
        let cycle = block
            .checked_mul(u32::try_from(phases.len()).map_err(|_| SignalError::TooManyPhases)?)
            .ok_or(SignalError::CycleOverflow)?;
        Ok(Self {
            phases,
            timing,
            block,
            cycle,
            offset: offset % cycle,
        })
    }
    pub fn phases(&self) -> &[Vec<ArmId>] {
        &self.phases
    }
    pub const fn cycle_ticks(&self) -> u32 {
        self.cycle
    }
    pub fn state_at(&self, tick: u64) -> (usize, SignalStage) {
        let position =
            (tick % u64::from(self.cycle) + u64::from(self.offset)) % u64::from(self.cycle);
        let phase = (position / u64::from(self.block)) as usize;
        let within = position % u64::from(self.block);
        let stage = if within < u64::from(self.timing.green_ticks) {
            SignalStage::Green
        } else if within < u64::from(self.timing.green_ticks + self.timing.amber_ticks) {
            SignalStage::Amber
        } else {
            SignalStage::AllRed
        };
        (phase, stage)
    }
    pub fn aspect(&self, arm: ArmId, tick: u64) -> SignalAspect {
        let (phase, stage) = self.state_at(tick);
        if self.phases.get(phase).is_some_and(|p| p.contains(&arm)) {
            match stage {
                SignalStage::Green => SignalAspect::Green,
                SignalStage::Amber => SignalAspect::Amber,
                SignalStage::AllRed => SignalAspect::Red,
            }
        } else {
            SignalAspect::Red
        }
    }
}
pub fn merge_gap_clear(eta: Option<u64>, minimum: u64) -> bool {
    eta.is_none_or(|v| v >= minimum)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edge(id: u64, v: (i64, i64), kind: JunctionRoadKind) -> IncidentEdge {
        IncidentEdge {
            edge_key: id,
            owner: id,
            outward: v,
            inbound: true,
            outbound: true,
            kind,
        }
    }
    #[test]
    fn same_ray_owners_merge_and_preserve_conservative_highway_kind() {
        let arms = detect_arms(&[
            edge(1, (-100, 0), JunctionRoadKind::Urban),
            edge(2, (-200, 1), JunctionRoadKind::HighwayRamp),
            edge(3, (100, 0), JunctionRoadKind::Urban),
            edge(4, (0, 100), JunctionRoadKind::Urban),
        ])
        .unwrap();
        assert_eq!(arms.len(), 3);
        assert_eq!(arms[0].kind, JunctionRoadKind::HighwayRamp);
        assert_eq!(classify_junction(&arms), JunctionControl::RampTerminalYield);
    }
    #[test]
    fn shallow_angle_mainline_ramp_merge_remains_priority_after_same_ray_collapse() {
        let arms = detect_arms(&[
            edge(1, (-100, 0), JunctionRoadKind::HighwayMainline),
            edge(2, (-200, 5), JunctionRoadKind::HighwayRamp),
            edge(3, (100, 0), JunctionRoadKind::HighwayMainline),
        ])
        .unwrap();
        assert_eq!(
            arms.len(),
            2,
            "the ramp and upstream mainline share one ray"
        );
        assert_eq!(classify_junction(&arms), JunctionControl::HighwayPriority);
    }

    #[test]
    fn two_arm_ramp_terminal_meeting_urban_road_yields() {
        let arms = detect_arms(&[
            edge(1, (-100, 0), JunctionRoadKind::HighwayRamp),
            edge(2, (100, 0), JunctionRoadKind::Urban),
        ])
        .unwrap();
        assert_eq!(classify_junction(&arms), JunctionControl::RampTerminalYield);
    }

    #[test]
    fn conflicting_approach_arms_never_share_a_green_phase() {
        let arms = detect_arms(&[
            edge(1, (-1, 0), JunctionRoadKind::Urban),
            edge(2, (1, 0), JunctionRoadKind::Urban),
            edge(3, (0, -1), JunctionRoadKind::Urban),
            edge(4, (0, 1), JunctionRoadKind::Urban),
        ])
        .unwrap();
        let phases = build_phases(&arms).unwrap();
        assert_eq!(phases.len(), 4);
        let c = SignalController::new(
            phases,
            SignalTiming {
                green_ticks: 10,
                amber_ticks: 3,
                all_red_ticks: 2,
            },
            0,
        )
        .unwrap();
        for t in 0..u64::from(c.cycle_ticks()) {
            assert!(
                (0..4)
                    .filter(|id| c.aspect(ArmId(*id), t) == SignalAspect::Green)
                    .count()
                    <= 1
            );
        }
    }
}
