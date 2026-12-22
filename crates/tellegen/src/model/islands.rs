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

use powerio::{AcBusSpecification, BalancedNetwork, BusId, BusType};
use powerio_tx::diagnostics::codes;
use powerio_tx::{IslandReferencePolicy, IslandReferenceReport};

use crate::api::{AcPfReferencePolicy, SolveDiagnostic};
use crate::error::{EngineError, IslandReferenceReason, IslandReferenceViolation};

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
    let isolated: std::collections::HashSet<_> = network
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
    // hosts no in-service generator is reported below.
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
    let mut diagnostics: Vec<SolveDiagnostic> = report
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
    diagnostics.extend(demoted_references(&report));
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

/// Where a case states its reference buses, for the AC power flow's `stated`
/// reference policy.
#[derive(Clone, Copy)]
#[cfg_attr(not(feature = "sensitivity"), allow(dead_code))]
pub(crate) enum StatedReferences<'a> {
    /// The network's buses typed reference. One is in service only where an
    /// in-service generator sits on it: the AC power flow sets any other
    /// aside under the `designate` policy.
    Network,
    /// A typed AC power flow instance's reference specifications, one per
    /// network bus row. The instance's equations hold one at its stated
    /// voltage with or without a generator, so it is in service wherever
    /// its island is energized.
    Specifications(&'a [AcBusSpecification]),
}

/// Refuse `network` under the `stated` reference policy unless every stated
/// reference bus is in service and every energized island states at least
/// one and has a bus that is not a reference. An island may state several;
/// the AC power flow holds each at its stated voltage and angle. `designate` accepts every network here.
#[cfg_attr(not(feature = "sensitivity"), allow(dead_code))]
pub(crate) fn require_stated_references(
    network: &BalancedNetwork,
    stated: StatedReferences<'_>,
    policy: AcPfReferencePolicy,
) -> Result<(), EngineError> {
    if policy == AcPfReferencePolicy::Designate {
        return Ok(());
    }
    let violations = stated_reference_violations(network, stated);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(EngineError::stated_references(violations))
    }
}

/// The islands of `network` that fail the `stated` reference policy, in order
/// of each island's first bus. An island is energized when an in-service
/// generator supplies it, as in [`energize`]. Each energized island must state
/// at least one reference, none of them out of service, and keep at least one
/// bus that is not a reference. A de-energized island needs none, but a
/// reference stated there is out of service.
#[cfg_attr(not(feature = "sensitivity"), allow(dead_code))]
pub(crate) fn stated_reference_violations(
    network: &BalancedNetwork,
    stated: StatedReferences<'_>,
) -> Vec<IslandReferenceViolation> {
    let partition = network.calc_islands();
    let references: Vec<BusId> = match stated {
        StatedReferences::Network => network
            .buses()
            .iter()
            .filter(|bus| bus.kind == BusType::Ref)
            .map(|bus| bus.id)
            .collect(),
        StatedReferences::Specifications(specifications) => network
            .buses()
            .iter()
            .zip(specifications)
            .filter(|(_, spec)| matches!(spec, AcBusSpecification::Reference { .. }))
            .map(|(bus, _)| bus.id)
            .collect(),
    };
    let ids = |buses: &[BusId]| buses.iter().map(|bus| bus.0).collect::<Vec<_>>();
    let mut violations = Vec::new();
    let mut stated_in = vec![Vec::new(); partition.islands.len()];
    for bus in references {
        match partition.island_of(bus) {
            Some(island) => stated_in[island].push(bus),
            // A specification can name a bus the network types isolated.
            None => violations.push(IslandReferenceViolation {
                reason: IslandReferenceReason::OutOfService,
                island: vec![bus.0],
                buses: vec![bus.0],
            }),
        }
    }
    let hosts_generator = |bus: BusId| {
        network
            .generators()
            .iter()
            .any(|generator| generator.in_service && generator.bus == bus)
    };
    for (island, references) in partition.islands.iter().zip(stated_in) {
        let (usable, out): (Vec<BusId>, Vec<BusId>) = references.into_iter().partition(|&bus| {
            island.is_supplied()
                && match stated {
                    StatedReferences::Network => hosts_generator(bus),
                    StatedReferences::Specifications(_) => true,
                }
        });
        let mut refuse = |reason, buses: &[BusId]| {
            violations.push(IslandReferenceViolation {
                reason,
                island: ids(&island.buses),
                buses: ids(buses),
            });
        };
        if !out.is_empty() {
            refuse(IslandReferenceReason::OutOfService, &out);
        } else if island.is_supplied() && usable.is_empty() {
            refuse(IslandReferenceReason::Missing, &[]);
        } else if island.is_supplied() && usable.len() == island.buses.len() {
            refuse(IslandReferenceReason::AllReference, &usable);
        }
    }
    violations.sort_by_key(|violation| violation.island[0]);
    violations
}

/// One `island_reference_demoted` finding per island that keeps a reference
/// after PowerIO demoted another to PQ for hosting no in-service generator.
/// An island left with none is reported by its designation instead.
fn demoted_references(report: &IslandReferenceReport) -> Vec<SolveDiagnostic> {
    let partition = &report.partition;
    let mut by_island = std::collections::BTreeMap::<usize, Vec<usize>>::new();
    for &bus in &report.demoted {
        let Some(island) = partition.island_of(bus) else {
            continue;
        };
        let designated = report
            .designated
            .iter()
            .any(|&other| partition.island_of(other) == Some(island));
        if !designated {
            by_island.entry(island).or_default().push(bus.0);
        }
    }
    by_island
        .into_values()
        .map(|buses| SolveDiagnostic {
            unserved_mw: None,
            code: "island_reference_demoted".to_owned(),
            message: match buses.as_slice() {
                [bus] => format!(
                    "reference bus {bus} hosts no in-service generator, so the solve treats \
                     it as a load (PQ) bus; its island keeps another reference"
                ),
                _ => format!(
                    "reference buses {buses:?} host no in-service generator, so the solve \
                     treats them as load (PQ) buses; their island keeps another reference"
                ),
            },
            buses,
        })
        .collect()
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
