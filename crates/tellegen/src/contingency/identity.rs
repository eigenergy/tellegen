//! Physical circuit identities in original bus numbering.

use serde::{Deserialize, Serialize};

use crate::contingency::model::DcModel;

/// Branch terminals and circuit id before bus contraction.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BranchIdentity {
    pub from_bus: usize,
    pub to_bus: usize,
    pub circuit: String,
    /// Physical transformer terminals in declared winding order.
    /// The analysis star id appears only in `to_bus`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub three_winding_buses: Option<[usize; 3]>,
    /// The transformer's circuit id, alongside `three_winding_buses`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub three_winding_circuit: Option<String>,
    /// One-based winding position, including on partially energized units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winding: Option<u8>,
    /// Original zero-based switch row for individually projected switches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_row: Option<usize>,
}

/// The PSS/E reader omits default circuit 1. The equipment index uses
/// position for an absent id, so a row after circuit 2 can also become 2.
/// Make the default explicit on the index copy only.
pub(crate) fn indexed_source(source: &powerio::BalancedNetwork) -> powerio::BalancedNetwork {
    use powerio::SourceFormat;
    let mut copy = source.clone();
    if !matches!(
        source.source_format(),
        SourceFormat::Psse | SourceFormat::PsseRawx
    ) || source.transformers_3w().len() < 2
    {
        return copy;
    }
    let named: std::collections::HashSet<_> = source
        .detailed_connectivity()
        .iter()
        .flat_map(|view| &view.component_metadata)
        .filter(|m| {
            m.component.component_type() == "transformer" && m.properties.contains_key("psse_eqid")
        })
        .map(|m| m.component.local_id())
        .collect();
    for (row, t) in source.transformers_3w().iter().enumerate() {
        if !t.extras.contains_key("id") && !t.uid.as_deref().is_some_and(|id| named.contains(id)) {
            copy.transformers_3w_mut()[row]
                .extras
                .insert("id".into(), "1".into());
        }
    }
    copy
}

pub(crate) fn identities(model: &DcModel) -> &[BranchIdentity] {
    model.identities.get_or_init(|| calc_identities(model))
}

fn calc_identities(model: &DcModel) -> Vec<BranchIdentity> {
    let parsed = model.parsed();
    let index = model.equipment_index();
    let mut ids: Vec<_> = model
        .branch_ids
        .iter()
        .zip(&model.branch_source_rows)
        .map(|(&row, &original)| {
            let (branch, circuit) = match original {
                Some(raw) => (
                    &parsed.branches()[raw],
                    index.circuit_ids()[raw].trim().to_owned(),
                ),
                None => (&model.network.branches()[row - 1], String::new()),
            };
            BranchIdentity {
                from_bus: branch.from.0,
                to_bus: branch.to.0,
                circuit,
                three_winding_buses: None,
                three_winding_circuit: None,
                winding: None,
                switch_row: None,
            }
        })
        .collect();
    for (p, switch) in parsed.switches().iter().enumerate() {
        let super::prepare::Placed::Row(row) = model.place("switch", p) else {
            continue;
        };
        let Some(e) = model.switch_branch(row) else {
            continue;
        };
        let id = &mut ids[e as usize];
        id.switch_row = Some(p);
        id.from_bus = switch.from.0;
        id.to_bus = switch.to.0;
        id.circuit = index.switch_ids()[p].trim().to_owned();
    }
    for (p, t) in parsed.transformers_3w().iter().enumerate() {
        let super::prepare::Placed::Row(row) = model.place("transformer_3w", p) else {
            continue;
        };
        let buses = t.windings.each_ref().map(|w| w.bus.0);
        let circuit = index.transformer_3w_ids()[p].trim();
        for (w, &bus) in buses.iter().enumerate() {
            let Some(e) = model.winding_index(row, w) else {
                continue;
            };
            let id = &mut ids[e as usize];
            id.winding = Some((w + 1) as u8);
            id.from_bus = bus;
            id.circuit = circuit.to_owned();
            id.three_winding_buses = Some(buses);
            id.three_winding_circuit = Some(circuit.to_owned());
        }
    }
    ids
}
