//! Island energization: the one place that decides which islands a solve
//! carries and where each is referenced, before PowerIO prepares the problem.
//!
//! PowerIO owns the rule. `BalancedNetwork::calc_islands` partitions the
//! energized buses (joined by in-service branches, closed switches, and
//! in-service three-winding transformers), and
//! `BalancedNetwork::assign_island_references` de-energizes every island no
//! in-service generator supplies and designates a reference, at the bus of the
//! largest generator, in each supplied island that has none. This module picks
//! the policy and reports each decision as a [`SolveDiagnostic`].
//!
//! PowerIO's preparation already grounds every reference it is given, so a
//! network that needs neither decision passes through unchanged.

use std::collections::HashSet;

use powerio::BalancedNetwork;
#[cfg(feature = "sensitivity")]
use powerio::{AcBusSpecification, BusId};
use powerio_tx::diagnostics::codes;
use powerio_tx::IslandReferencePolicy;

use crate::api::SolveDiagnostic;
#[cfg(feature = "sensitivity")]
use crate::error::{EngineError, ErrorCode};

/// Which stated references count when deciding whether a supplied island needs
/// one designated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReferencePolicy {
    /// Any bus typed reference (PowerIO's `DesignateMissing`). The
    /// typed-instance preparations use the network's bus types as stated.
    Stated,
    /// Only a reference bus that hosts an in-service generator (PowerIO's
    /// `DesignateMissingSupplied`, which demotes one that hosts none to PQ).
    /// PowerIO normalization demotes a generator-less reference to PQ, so the
    /// paths that normalize first need a generator-hosted one.
    GeneratorHosted,
}

impl ReferencePolicy {
    fn powerio(self) -> IslandReferencePolicy {
        match self {
            Self::Stated => IslandReferencePolicy::DesignateMissing,
            Self::GeneratorHosted => IslandReferencePolicy::DesignateMissingSupplied,
        }
    }
}

/// The outcome of [`energize`]: the adjusted network when anything changed, and
/// what changed.
pub(crate) struct Energized {
    network: Option<BalancedNetwork>,
    pub(crate) diagnostics: Vec<SolveDiagnostic>,
}

impl Energized {
    /// The network to prepare: the adjusted copy, or `original` when nothing
    /// changed.
    pub(crate) fn network<'a>(&'a self, original: &'a BalancedNetwork) -> &'a BalancedNetwork {
        self.network.as_ref().unwrap_or(original)
    }

    /// The adjusted copy, when anything changed.
    pub(crate) fn into_network(self) -> Option<BalancedNetwork> {
        self.network
    }
}

/// PowerIO excludes buses already typed isolated before island assignment.
pub(crate) fn stated_isolated_demand(network: &BalancedNetwork) -> Option<SolveDiagnostic> {
    let isolated: HashSet<_> = network
        .buses()
        .iter()
        .filter(|bus| bus.kind == powerio::BusType::Isolated)
        .map(|bus| bus.id)
        .collect();
    if isolated.is_empty() {
        return None;
    }
    let mut buses = std::collections::BTreeSet::new();
    let mut power = 0.0;
    for load in network
        .loads()
        .iter()
        .filter(|l| l.in_service && l.p > 0.0 && isolated.contains(&l.bus))
    {
        buses.insert(load.bus.0);
        power += load.p;
    }
    let mw = power * network.base_mva() / network.per_unit_base();
    (!buses.is_empty()).then(|| SolveDiagnostic {
        code: "island_deenergized".into(),
        message: format!("Isolated buses carry {mw} MW of disconnected positive active demand."),
        buses: buses.into_iter().collect(),
        unserved_mw: Some(mw),
    })
}

/// De-energize the unsupplied islands of `network` and designate a reference
/// in each supplied island that has none under `policy`, through PowerIO's
/// `assign_island_references`.
pub(crate) fn energize(network: &BalancedNetwork, policy: ReferencePolicy) -> Energized {
    let mut adjusted = network.clone();
    let report = adjusted.assign_island_references(policy.powerio());
    // PowerIO states one finding per island it changed, in partition order,
    // with the island's de-energized buses and designated reference recorded
    // alongside in the same order. Its findings are reported as they stand:
    // the de-energized finding names the in-service load left unserved and,
    // for an island an HVDC line fed, the lines taken out of service with it
    // and the power they scheduled into it. A reference demoted because it
    // hosts no in-service generator is not reported, as before.
    // A negative injection at an isolated bus cannot serve its disconnected
    // customers. Measure physical positive demand separately from net load.
    let mut demand_mw = std::collections::HashMap::new();
    if !report.de_energized_islands.is_empty() {
        let scale = network.base_mva() / network.per_unit_base();
        for load in network
            .loads()
            .iter()
            .filter(|load| load.in_service && load.p > 0.0)
        {
            *demand_mw.entry(load.bus).or_insert(0.0) += load.p * scale;
        }
    }
    let mut de_energized = report.de_energized_islands.iter();
    let mut designated = report.designated.iter();
    let diagnostics = report
        .diagnostics
        .iter()
        .filter_map(|finding| {
            let code = finding.code();
            if code == codes::CANONICALIZE_ISLAND_DE_ENERGIZED.code
                || code == codes::CANONICALIZE_ISLAND_HVDC_FED_DE_ENERGIZED.code
            {
                let island = de_energized.next()?;
                let unserved_mw: f64 = island
                    .buses
                    .iter()
                    .filter_map(|bus| demand_mw.get(bus))
                    .sum();
                let net_mw = island.unserved_load * network.base_mva() / network.per_unit_base();
                let mut message = finding.message().to_owned();
                if (unserved_mw - net_mw).abs() > 1e-8 {
                    message.push_str(&format!(
                        " Disconnected positive active demand is {unserved_mw} MW."
                    ));
                }
                Some(SolveDiagnostic {
                    unserved_mw: Some(unserved_mw),
                    code: "island_deenergized".to_owned(),
                    message,
                    buses: island.buses.iter().map(|bus| bus.0).collect(),
                })
            } else if code == codes::CANONICALIZE_ISLAND_REFERENCE_DESIGNATED.code {
                let bus = designated.next()?;
                Some(SolveDiagnostic {
                    unserved_mw: None,
                    code: "island_reference_designated".to_owned(),
                    message: finding.message().to_owned(),
                    buses: vec![bus.0],
                })
            } else {
                None
            }
        })
        .collect();
    // PowerIO's report says whether the assignment changed anything; a
    // network that needed nothing is prepared as given.
    let changed = !report.designated.is_empty()
        || !report.demoted.is_empty()
        || !report.de_energized.is_empty();
    Energized {
        network: changed.then_some(adjusted),
        diagnostics,
    }
}

/// Refuse an AC power flow unless every energized island has at least one
/// in-service reference bus and at least one bus that is not a reference. An
/// island is energized when an in-service generator supplies it, as in
/// [`energize`]. An island may have several references; the AC power flow
/// holds each one at its stated voltage and angle.
///
/// For a plain network (`specifications` is `None`) the references are its
/// reference-typed buses, and one is in service when an in-service generator
/// sits on it, the rule [`ReferencePolicy::GeneratorHosted`] applies. For a
/// typed instance they are its `Reference` specifications, one per network
/// bus row, which hold their voltage with or without a generator.
#[cfg(feature = "sensitivity")]
pub(crate) fn require_island_references(
    network: &BalancedNetwork,
    specifications: Option<&[AcBusSpecification]>,
) -> Result<(), EngineError> {
    let generators = network.generators();
    let specified: Option<HashSet<BusId>> = specifications.map(|specifications| {
        network
            .buses()
            .iter()
            .zip(specifications)
            .filter(|(_, spec)| matches!(spec, AcBusSpecification::Reference { .. }))
            .map(|(bus, _)| bus.id)
            .collect()
    });
    let mut problems = Vec::new();
    for island in network.calc_islands().islands {
        if !island.is_supplied() {
            continue;
        }
        let (live, dead): (Vec<BusId>, Vec<BusId>) = match &specified {
            Some(references) => (
                island
                    .buses
                    .iter()
                    .copied()
                    .filter(|bus| references.contains(bus))
                    .collect(),
                Vec::new(),
            ),
            None => island.references.iter().partition(|&&bus| {
                island
                    .generators
                    .iter()
                    .any(|&row| generators[row].bus == bus)
            }),
        };
        let name = island_name(&island.buses);
        if live.is_empty() {
            problems.push(match dead.as_slice() {
                [] => format!("{name} has no reference bus"),
                [bus] => format!(
                    "{name} has no in-service reference bus: reference bus {} has no \
                     in-service generator",
                    bus.0
                ),
                buses => format!(
                    "{name} has no in-service reference bus: reference buses {} have no \
                     in-service generator",
                    join(buses.iter().map(|bus| bus.0))
                ),
            });
        } else if live.len() == island.buses.len() {
            problems.push(format!("{name} has only reference buses"));
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(EngineError::new(
        ErrorCode::IslandReference,
        format!(
            "the AC power flow needs an in-service reference bus and a non-reference bus \
             in every energized island: {}",
            problems.join("; ")
        ),
    ))
}

/// The island of `buses` in a message: every bus of a small island, the
/// size and first bus of a large one.
#[cfg(feature = "sensitivity")]
fn island_name(buses: &[BusId]) -> String {
    const LISTED: usize = 12;
    match buses {
        [bus] => format!("the island of bus {}", bus.0),
        _ if buses.len() <= LISTED => {
            format!(
                "the island of buses {}",
                join(buses.iter().map(|bus| bus.0))
            )
        }
        _ => format!(
            "the island of {} buses that contains bus {}",
            buses.len(),
            buses[0].0
        ),
    }
}

#[cfg(feature = "sensitivity")]
fn join(ids: impl Iterator<Item = usize>) -> String {
    ids.map(|id| id.to_string()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupplied_islands_are_isolated_and_unreferenced_ones_designated() {
        let network = crate::model::parse_matpower(crate::model::CASE_ISLANDS).expect("parse");
        let energized = energize(&network, ReferencePolicy::Stated);
        let codes: Vec<(&str, &[usize])> = energized
            .diagnostics
            .iter()
            .map(|d| (d.code.as_str(), d.buses.as_slice()))
            .collect();
        assert_eq!(
            codes,
            [
                ("island_reference_designated", &[6][..]),
                ("island_deenergized", &[7, 8][..]),
            ]
        );
        // PowerIO reports the islands in partition order.
        assert!(
            energized.diagnostics[1]
                .message
                .contains("20 MW of in-service load"),
            "{}",
            energized.diagnostics[1].message
        );
        let adjusted = energized.network(&network);
        let kinds: Vec<powerio::BusType> = adjusted.buses().iter().map(|bus| bus.kind).collect();
        assert_eq!(kinds[0], powerio::BusType::Ref);
        assert_eq!(kinds[5], powerio::BusType::Ref);
        assert_eq!(kinds[6], powerio::BusType::Isolated);
        assert_eq!(kinds[7], powerio::BusType::Isolated);
    }

    #[test]
    fn an_offsetting_injection_does_not_erase_disconnected_demand() {
        let mut network = crate::model::parse_matpower(crate::model::CASE_ISLANDS).unwrap();
        network
            .loads_mut()
            .push(powerio::Load::new(powerio::BusId(7), -20.0, 0.0));
        let finding = energize(&network, ReferencePolicy::Stated)
            .diagnostics
            .into_iter()
            .find(|d| d.code == "island_deenergized")
            .unwrap();
        assert_eq!(finding.unserved_mw, Some(20.0));
    }

    #[test]
    fn a_single_referenced_island_passes_through_unchanged() {
        let network = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        let energized = energize(&network, ReferencePolicy::Stated);
        assert!(energized.diagnostics.is_empty());
        assert!(energized.into_network().is_none());
    }

    #[test]
    fn a_generator_less_reference_counts_only_when_stated_references_do() {
        // Bus 1 is the reference but its generator is out of service; bus 3
        // keeps one.
        let mut network = crate::model::parse_matpower(crate::model::CASE3).expect("parse");
        network.generators_mut()[0].in_service = false;
        let stated = energize(&network, ReferencePolicy::Stated);
        assert!(stated.diagnostics.is_empty());
        let hosted = energize(&network, ReferencePolicy::GeneratorHosted);
        assert_eq!(hosted.diagnostics.len(), 1);
        assert_eq!(hosted.diagnostics[0].buses, [3]);
    }

    #[test]
    fn an_island_fed_only_over_hvdc_reports_the_line_it_loses() {
        // Bus 4 has load and no generator; the line from bus 3 schedules 10 MW
        // into it. PowerIO de-energizes the island and takes the line out of
        // service with it, and its finding names the line and the infeed.
        let case = crate::model::CASE3.replace(
            " 3 2 0  0  0 0 1 1 0 230 1 1.1 0.9;\n",
            " 3 2 0  0  0 0 1 1 0 230 1 1.1 0.9;\n 4 1 5 0  0 0 1 1 0 230 1 1.1 0.9;\n",
        );
        let mut network = crate::model::parse_matpower(&case).expect("parse");
        let mut line = powerio::Hvdc::new(powerio::BusId(3), powerio::BusId(4));
        line.pf = 10.0;
        line.pt = 10.0;
        network.hvdc_mut().push(line);
        let energized = energize(&network, ReferencePolicy::Stated);
        assert_eq!(energized.diagnostics.len(), 1);
        let finding = &energized.diagnostics[0];
        assert_eq!(finding.code, "island_deenergized");
        assert_eq!(finding.buses, [4]);
        assert!(
            finding.message.contains("(3-4) schedule 10 MW into it"),
            "{}",
            finding.message
        );
        assert!(!energized.network(&network).hvdc()[0].in_service);
    }
}
