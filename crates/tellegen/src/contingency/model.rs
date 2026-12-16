//! Index a prepared AC island for DC contingency calculations.
//! PowerIO supplies the branch columns, transformer lowering and bus totals.

use std::collections::HashMap;
use std::sync::Arc;

use powerio::{
    BalancedNetwork, BranchSusceptanceFormula, IndexedNetwork, PsseEquipmentIndex,
    SharedPsseEquipmentIndex,
};
use powerio_matrix::{AnalysisBranchSource, DcOperators};
use powerio_prob::DcPfInstance;

use super::error::{invalid, unsupported, Result};
use super::prepare::{prepare, BusNumbering, Origin, Placed, Prepare, PrepareReport, Prepared};
use super::{devices, equipment};

/// Dense DC branch and injection data in per unit. Bus arrays follow the
/// analysis network, branch arrays follow PowerIO's active operator columns
/// and generator arrays follow the in-service generator rows. Indices are
/// zero-based unless a field explicitly identifies a one-based position.
/// Keep the parallel arrays aligned when changing operating settings.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DcModel {
    /// The PowerIO analysis network, including synthetic star buses and branches.
    pub network: BalancedNetwork,
    /// The formula used to assemble the branch columns.
    pub formula: BranchSusceptanceFormula,
    nominal_ratios: bool,
    scaled: bool,
    diagnostics: Vec<powerio::Diagnostic>,
    /// Prepared network before PowerIO expands the star windings.
    source: BalancedNetwork,
    /// Number of prepared bus rows preceding the synthetic star points.
    pub n_source_buses: usize,
    /// Live dense branches by prepared transformer row, in winding order.
    pub transformer_3w_windings: Vec<Vec<u32>>,
    /// Dense branch indexed by prepared transformer row and winding position.
    winding_rows: Vec<[Option<u32>; 3]>,
    /// Dense branch indexed by prepared switch row.
    switch_rows: Vec<Option<u32>>,
    /// Number of analysis bus rows, including isolated buses.
    pub n: usize,
    /// Number of active branch columns before switching.
    pub m: usize,
    /// Number of active generator rows, including projected terminals.
    pub k: usize,
    /// Dense endpoints (`+1` at `from`, `-1` at `to` in the incidence matrix).
    pub br_from: Vec<usize>,
    pub br_to: Vec<usize>,
    /// Signed branch susceptance. The default is `-x / (r² + x²)` at
    /// nominal winding ratios, negative for inductive branches.
    pub b: Vec<f64>,
    /// Branch switching state (1 closed, 0 open). Every dense branch starts
    /// closed. Set an entry to zero to open its branch.
    pub sw: Vec<f64>,
    /// The phase shift contributes `b * shift` to the affine branch flow
    /// `f = -b sw (va_from - va_to) + sw flow_offset`.
    pub flow_offset: Vec<f64>,
    /// Per-unit apparent-power limits A, B and C shared by both ends.
    /// Zero is a binding limit. Positive infinity means unbounded.
    pub rate: [Vec<f64>; 3],
    /// Per-unit active demand per bus.
    pub demand: Vec<f64>,
    /// Native HVDC injection per bus for a supplied instance. Projected
    /// terminals contribute only through `gen_pg`.
    pub hvdc: Vec<f64>,
    /// Reactive injection from the same terminal rows and treatment.
    pub(crate) hvdc_reactive: Vec<f64>,
    /// Per-unit shunt conductance withdrawal per bus.
    pub shunt_conductance: Vec<f64>,
    /// Bus each in-service generator injects at, dense index.
    pub gen_bus: Vec<usize>,
    /// Per-unit generator setpoints, the source's dispatch.
    pub gen_pg: Vec<f64>,
    /// The reference bus, dense index.
    pub ref_bus: usize,
    /// Physical MVA per unit of active or reactive power.
    pub base_mva: f64,
    /// Dense bus index -> prepared bus id (see [`Self::bus_numbering`]).
    pub bus_ids: Vec<usize>,
    pub bus_uids: Vec<Option<String>>,
    /// Base voltage in kV per dense bus, or zero if absent.
    pub bus_kv: Vec<f64>,
    /// Area number per dense bus.
    pub bus_area: Vec<usize>,
    /// One-based row in the lowered branch table for each dense branch.
    pub branch_ids: Vec<usize>,
    pub branch_uids: Vec<Option<String>>,
    /// Original zero-based branch row, absent for switches and windings.
    pub branch_source_rows: Vec<Option<usize>>,
    /// PowerIO operator identities in dense branch order.
    pub branch_identities: Vec<String>,
    /// One-based position of each online generator in the prepared table.
    pub gen_ids: Vec<usize>,
    /// Original zero-based row, absent for projected device injections.
    pub gen_source_rows: Vec<Option<usize>>,
    /// Energized analysis buses, including synthetic star points.
    pub live: Vec<bool>,
    /// Whether this generator represents a converter or shunt compensator.
    pub gen_synthetic: Vec<bool>,
    /// HVDC lines projected onto generator rows.
    pub dc_links: Vec<DcLink>,
    /// Placements of original rows when preparation changed the input.
    pub(crate) origin: Option<Arc<Origin>>,
    /// Changes made before assembling the operators.
    pub preparation: PrepareReport,
    /// Every dense branch identity, built once on first use.
    pub(crate) identities: std::sync::OnceLock<Vec<crate::contingency::identity::BranchIdentity>>,
    /// Shared index of the original equipment.
    equipment: std::sync::OnceLock<SharedPsseEquipmentIndex>,
}

impl DcModel {
    /// Retain the module's findings. A PowerIO error cannot be screened.
    pub fn from_module(
        module: &powerio::PioModule<BalancedNetwork>,
        options: &Prepare,
    ) -> Result<Self> {
        if let Some(d) = module
            .diagnostics()
            .iter()
            .find(|d| d.severity() >= powerio::DiagnosticSeverity::Error)
        {
            return Err(invalid(format!("{} {}", d.code(), d.message())));
        }
        // PowerIO 0.12 groups omitted PSS/E sections under one code.
        // Only the section header identifies unmodeled series FACTS.
        if let Some(d) = module.diagnostics().iter().find(|d| {
            d.code() == powerio_tx::diagnostics::codes::READ_PSSE_SECTION_UNSUPPORTED.code
                && d.message().starts_with("PSS/E FACTS DEVICE section:")
        }) {
            return Err(unsupported(format!("{} {}", d.code(), d.message())));
        }
        let mut model = Self::prepared(module.value(), options)?;
        model.diagnostics = module.diagnostics().to_vec();
        model.preparation.notes.extend(
            model
                .diagnostics
                .iter()
                .map(|d| format!("{} {}", d.code(), d.message())),
        );
        Ok(model)
    }

    /// PowerIO findings retained from a module or a supplied instance.
    pub fn diagnostics(&self) -> &[powerio::Diagnostic] {
        &self.diagnostics
    }

    /// Build the default study of the reference island.
    pub fn from_network(source: &BalancedNetwork) -> Result<Self> {
        Self::prepared(source, &Prepare::default())
    }

    /// Prepare the source under explicit merge, island and device settings.
    pub fn prepared(source: &BalancedNetwork, options: &Prepare) -> Result<Self> {
        Self::from_prepared(prepare(source, options)?)
    }

    /// Consume a study copy once. Reapplying preparation would lose its row maps.
    pub fn from_prepared(prepared: Prepared) -> Result<Self> {
        let net = &prepared.network;
        let study = equipment::analysis_network(net)?;
        let instance = DcPfInstance::from_network(study.into_owned())
            .map_err(invalid)?
            .with_branch_susceptance_formula(BranchSusceptanceFormula::SeriesSusceptance);
        let mut model = Self::build(net, &instance, true)?;
        if !prepared.switch_rows.is_empty() {
            let dense: HashMap<_, _> = model
                .branch_ids
                .iter()
                .enumerate()
                .map(|(e, &id)| (id - 1, e as u32))
                .collect();
            model.switch_rows = prepared
                .switch_rows
                .iter()
                .map(|row| row.and_then(|i| dense.get(&i).copied()))
                .collect();
        }
        if let Some(origin) = prepared.origin {
            let inverse = |table, n| {
                (0..n)
                    .filter_map(|raw| match origin.place(table, raw) {
                        Placed::Row(i) => Some((i, raw)),
                        Placed::Gone(_) => None,
                    })
                    .collect::<HashMap<_, _>>()
            };
            let branches = inverse("branch", origin.source.branches().len());
            let machines = inverse("generator", origin.source.generators().len());
            for row in &mut model.branch_source_rows {
                *row = row.and_then(|i| branches.get(&i).copied());
            }
            for row in &mut model.gen_source_rows {
                *row = row.and_then(|i| machines.get(&i).copied());
            }
            model.origin = Some(Arc::new(origin));
        }
        let mut report = prepared.report;
        report.notes.append(&mut model.preparation.notes);
        model.preparation = report;
        Ok(model)
    }

    /// Use the exact series impedance, formula and HVDC policy of a supplied
    /// PowerIO instance. This path skips preparation and device projection.
    /// Bus powers must match the equipment setpoints so individual generator
    /// and load outages can be applied to the same operating point.
    pub fn from_instance(instance: &DcPfInstance) -> Result<Self> {
        let net = instance.network();
        net.validate().map_err(invalid)?;
        equipment::check_switch_ids(net)?;
        if let Some(row) = net.generators().iter().position(devices::is_synthetic) {
            return Err(invalid(format!(
                "generator row {row} uses a reserved terminal identity. Build a projected study with DcModel::from_prepared"
            )));
        }
        let stated = DcPfInstance::from_network_with_hvdc(net.clone(), instance.hvdc_treatment())
            .map_err(invalid)?;
        if stated.specifications() != instance.specifications() {
            return Err(unsupported(
                "the supplied DC bus specifications differ from the network setpoints",
            ));
        }
        match equipment::analysis_network(net)? {
            std::borrow::Cow::Borrowed(_) => Self::build(net, instance, false),
            std::borrow::Cow::Owned(study) => Self::build(
                net,
                &instance.clone().with_network(study).map_err(invalid)?,
                false,
            ),
        }
    }

    /// The prepared case before transformer lowering.
    pub fn source(&self) -> &BalancedNetwork {
        &self.source
    }

    /// The original network for equipment binding.
    pub fn parsed(&self) -> &BalancedNetwork {
        self.origin.as_ref().map_or(self.source(), |o| &o.source)
    }

    /// Reuse the original circuit and machine identifiers for each binding.
    pub fn equipment_index(&self) -> PsseEquipmentIndex<'_> {
        self.equipment
            .get_or_init(|| {
                SharedPsseEquipmentIndex::new(super::identity::indexed_source(self.parsed()))
            })
            .index()
    }

    pub fn bus_numbering(&self) -> BusNumbering {
        self.preparation.bus_numbering
    }

    /// Original id or the survivor id after a merge.
    pub fn carrier(&self, id: usize) -> usize {
        self.origin.as_ref().map_or(id, |o| o.carrier(id))
    }

    /// Prepared position of a source row before dense indexing.
    pub fn place(&self, component: &str, row: usize) -> Placed {
        self.origin.as_ref().map_or_else(
            || super::prepare::original(self.source(), component, row),
            |o| o.place(component, row),
        )
    }

    /// Original branch rows removed by a merge or island selection.
    pub fn uncarried_branches(&self) -> Vec<(usize, String)> {
        (0..self.parsed().branches().len())
            .filter_map(|i| match self.place("branch", i) {
                Placed::Gone(s) => Some((i, s)),
                Placed::Row(_) => None,
            })
            .collect()
    }

    /// Study bus id at a dense bus index.
    pub fn report_bus(&self, dense: usize) -> usize {
        self.bus_ids[dense]
    }

    pub fn is_star_bus(&self, k: usize) -> bool {
        (self.n_source_buses..self.n).contains(&k)
    }

    /// Identity of a dense branch in the original circuit numbering.
    pub fn branch_identity(&self, e: usize) -> &super::identity::BranchIdentity {
        &super::identity::identities(self)[e]
    }

    /// Dense column of a prepared switch, when individually operable.
    pub fn switch_branch(&self, row: usize) -> Option<u32> {
        self.switch_rows.get(row).copied().flatten()
    }

    /// Dense column of a live winding by prepared transformer row and
    /// zero-based terminal position in the physical winding order.
    pub fn winding_index(&self, row: usize, winding: usize) -> Option<u32> {
        self.winding_rows.get(row)?.get(winding).copied().flatten()
    }

    /// Find a live winding by its prepared bus only when unambiguous.
    pub fn winding_branch(&self, row: usize, bus: powerio::BusId) -> Option<u32> {
        let t = self.source().transformers_3w().get(row)?;
        let mut active = t
            .windings
            .iter()
            .enumerate()
            .filter(|(_, w)| w.bus == bus)
            .filter_map(|(i, _)| self.winding_index(row, i));
        let first = active.next()?;
        active.next().is_none().then_some(first)
    }

    pub(crate) fn validate_dc_links(&self) -> Result<()> {
        let mut terminals = std::collections::HashSet::new();
        for link in &self.dc_links {
            for &b in &link.buses {
                if b as usize >= self.n || self.live.get(b as usize).is_none() {
                    return Err(invalid("invalid projected DC terminal bus"));
                }
            }
            for &j in &link.machines {
                let i = j as usize;
                if i >= self.k
                    || self.gen_synthetic.get(i) != Some(&true)
                    || !self
                        .gen_bus
                        .get(i)
                        .is_some_and(|&bus| link.buses.iter().any(|&b| b as usize == bus))
                    || !terminals.insert(j)
                {
                    return Err(invalid("invalid or repeated projected DC terminal machine"));
                }
            }
        }
        Ok(())
    }

    /// Machines on a link that lost a live terminal.
    /// An endpoint outside the original study island is a fixed boundary.
    pub(crate) fn cut_terminals<'a>(
        &'a self,
        cut: impl Fn(usize) -> bool + 'a,
    ) -> impl Iterator<Item = u32> + 'a {
        self.dc_links.iter().flat_map(move |link| {
            let blocked = link
                .buses
                .iter()
                .any(|&b| self.live[b as usize] && cut(b as usize));
            link.machines.iter().copied().filter(move |_| blocked)
        })
    }

    /// Prepared rating overrides use per-unit values. Check the three
    /// columns before building a study that can select any of them.
    pub(crate) fn validate_ratings(&self, rates: &[Vec<f64>; 3]) -> Result<()> {
        if !self.base_mva.is_finite() || self.base_mva <= 0. {
            return Err(invalid("ratings require a positive finite MVA base"));
        }
        for (set, column) in ['A', 'B', 'C'].into_iter().zip(rates) {
            if column.len() != self.m {
                return Err(invalid(format!(
                    "rating {set} has {} entries for {} branches",
                    column.len(),
                    self.m
                )));
            }
            for (e, &rate) in column.iter().enumerate() {
                if rate == f64::INFINITY {
                    continue;
                }
                let physical = rate * self.base_mva;
                if rate < 0. || !physical.is_finite() || (rate > 0. && physical == 0.) {
                    return Err(invalid(format!(
                        "invalid rating {set} at analysis branch {}",
                        e + 1
                    )));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn validate_switches(&self) -> Result<()> {
        if self.sw.len() != self.m || self.sw.iter().any(|&s| s != 0. && s != 1.) {
            return Err(invalid("each branch must be closed (1) or open (0)"));
        }
        Ok(())
    }

    /// Active flow in per unit, positive from the first terminal to the
    /// second. Supply the analysis bus angles in radians, including stars.
    pub fn branch_flows(&self, angles: &[f64]) -> Result<Vec<f64>> {
        self.validate_switches()?;
        if angles.len() != self.n || angles.iter().any(|v| !v.is_finite()) {
            return Err(invalid(format!(
                "expected {} finite bus angles in radians",
                self.n
            )));
        }
        (0..self.m)
            .map(|e| {
                let delta = angles[self.br_from[e]] - angles[self.br_to[e]];
                let flow = self.sw[e] * (-self.b[e] * delta + self.flow_offset[e]);
                flow.is_finite()
                    .then_some(flow)
                    .ok_or_else(|| invalid(format!("nonfinite flow at column {e}")))
            })
            .collect()
    }

    /// Scale the DC slope and phase injection together using the voltage
    /// magnitudes in the analysis network. For winding ratios t1 and t2
    /// the scale on nominal series admittance is Vf Vt / (t1 t2). A supplied
    /// operator may already include the effective tap t1/t2 and the secondary
    /// referral t2². Account for each only once. This operation is idempotent.
    /// Scale the intact base case before applying outages. The first call
    /// uses the current switch states to reconstruct synthetic stars.
    /// A star with every leg open has no positive voltage for scaling.
    pub fn scale_to_stated_voltages(&mut self) -> Result<()> {
        if self.scaled {
            return Ok(());
        }
        // A star point has no external injection. Its physical voltage
        // follows from the current balance at the terminal settings.
        let stars = (self.n_source_buses < self.n)
            .then(|| super::stated::magnitudes(self))
            .transpose()?;
        let magnitude = |bus: usize| {
            stars
                .as_ref()
                .map_or_else(|| self.network.buses()[bus].vm, |v| v[bus])
        };
        let mut b = Vec::with_capacity(self.m);
        let mut offset = Vec::with_capacity(self.m);
        for (e, &id) in self.branch_ids.iter().enumerate() {
            let branch = &self.network.branches()[id - 1];
            let vf = magnitude(self.br_from[e]);
            let vt = magnitude(self.br_to[e]);
            let mut scale = vf * vt;
            if !self.formula.reads_tap() {
                scale /= branch.calc_divisible_tap(id - 1).map_err(invalid)?;
            }
            if self.nominal_ratios {
                scale /= equipment::referral_factor(branch).unwrap_or(1.);
            }
            let slope = self.b[e] * scale;
            let injection = self.flow_offset[e] * scale;
            if vf <= 0.
                || vt <= 0.
                || !slope.is_finite()
                || !injection.is_finite()
                || (slope == 0. && self.b[e] != 0.)
            {
                return Err(invalid(format!(
                    "cannot scale branch at row {} to the stored voltages",
                    id - 1
                )));
            }
            b.push(slope);
            offset.push(injection);
        }
        self.b = b;
        self.flow_offset = offset;
        self.scaled = true;
        Ok(())
    }

    fn build(
        source: &BalancedNetwork,
        instance: &DcPfInstance,
        nominal_ratios: bool,
    ) -> Result<Self> {
        let net = instance.network();
        net.check_base_mva().map_err(invalid)?;
        if net.storage().iter().any(|s| s.in_service) {
            return Err(unsupported(
                "DC contingency studies do not model active storage",
            ));
        }
        if net.static_var_compensators().iter().any(|s| s.in_service) {
            return Err(unsupported(
                "project active compensators before building a DC instance",
            ));
        }
        let view = IndexedNetwork::new(net);
        view.check_closed_switches().map_err(invalid)?;
        let ref_bus = view.reference_bus_index().map_err(invalid)?;
        let lowered = view.network().clone();
        check_isolated(&view)?;
        let base = view.per_unit_base();
        let base_mva = view.base_mva();
        let n = view.n();
        let operators = DcOperators::build(instance).map_err(invalid)?;
        let formula = operators.branch_susceptance_formula();
        let rows = operators.branch_rows();
        let m = rows.len();
        if n.max(m).max(lowered.generators().len()) > u32::MAX as usize {
            return Err(unsupported("the dense study indices exceed 32 bits"));
        }
        let mut b = operators.calc_branch_susceptances().to_vec();
        let mut flow_offset = operators.calc_branch_phase_shift_injection();
        let mut br_from = Vec::with_capacity(m);
        let mut br_to = Vec::with_capacity(m);
        let mut rate: [Vec<f64>; 3] = std::array::from_fn(|_| Vec::with_capacity(m));
        let mut branch_uids = Vec::with_capacity(m);
        let mut branch_source_rows = Vec::with_capacity(m);
        let mut winding_rows = vec![[None; 3]; source.transformers_3w().len()];
        for (e, &row) in rows.iter().enumerate() {
            let branch = &lowered.branches()[row];
            let dense = |id| {
                view.bus_index(id)
                    .ok_or_else(|| invalid(format!("branch row {row} references missing bus {id}")))
            };
            br_from.push(dense(branch.from)?);
            br_to.push(dense(branch.to)?);
            branch_uids.push(branch.uid.clone());
            for (ratings, value) in
                rate.iter_mut()
                    .zip([branch.rate_a, branch.rate_b, branch.rate_c])
            {
                let rating = equipment::scaled_rating(value, base).ok_or_else(|| {
                    invalid(format!(
                        "branch row {row} rating exceeds the per-unit range"
                    ))
                })?;
                ratings.push(rating);
            }
            let source_row = match operators.analysis_sources()[e] {
                AnalysisBranchSource::ThreeWindingTransformerWinding {
                    transformer_row,
                    winding,
                } => {
                    winding_rows[transformer_row][winding] = Some(e as u32);
                    None
                }
                AnalysisBranchSource::Branch { row } => Some(row),
                _ => return Err(unsupported("unknown PowerIO analysis branch type")),
            };
            branch_source_rows.push(source_row);
            // The AC impedance includes the secondary ratio squared. For
            // unit winding ratios evaluate PowerIO's column on nominal Z.
            if nominal_ratios {
                if let Some(k) = equipment::referral_factor(branch) {
                    let mut nominal = branch.clone();
                    nominal.r /= k;
                    nominal.x /= k;
                    let column = formula
                        .calc_dc_column(&nominal, row, net.is_normalized())
                        .map_err(invalid)?
                        .ok_or_else(|| {
                            invalid(format!("branch row {row} has no finite nominal impedance"))
                        })?;
                    b[e] = -column.weight;
                    flow_offset[e] = b[e] * column.shift;
                }
            }
        }
        let transformer_3w_windings = winding_rows
            .iter()
            .map(|w| w.iter().flatten().copied().collect())
            .collect();
        let branch_ids: Vec<usize> = rows.iter().map(|&row| row + 1).collect();

        let demand: Vec<f64> = view.pd().iter().map(|p| p / base).collect();
        let (hvdc, hvdc_reactive) = match instance.hvdc_treatment() {
            powerio_tx::HvdcTreatment::FixedInjection => (
                view.p_hvdc().iter().map(|p| p / base).collect::<Vec<_>>(),
                view.q_hvdc().iter().map(|q| q / base).collect::<Vec<_>>(),
            ),
            powerio_tx::HvdcTreatment::Ignore => (vec![0.; n], vec![0.; n]),
            _ => return Err(unsupported("unknown PowerIO HVDC treatment")),
        };
        let shunt_conductance: Vec<f64> = view.gs().iter().map(|g| g / base).collect();

        let mut gen_bus = Vec::new();
        let mut gen_pg = Vec::new();
        let mut gen_ids = Vec::new();
        let mut gen_source_rows = Vec::new();
        let mut gen_synthetic = Vec::new();
        for (row, generator) in view.in_service_gens() {
            let Some(bus) = view.bus_index(generator.bus) else {
                return Err(invalid(format!(
                    "generator row {row} names bus {} which the network does not declare",
                    generator.bus
                )));
            };
            gen_bus.push(bus);
            gen_pg.push(generator.pg / base);
            gen_ids.push(row + 1);
            gen_source_rows.push((!devices::is_synthetic(generator)).then_some(row));
            gen_synthetic.push(devices::is_synthetic(generator));
        }

        let bus_ids: Vec<usize> = operators.bus_ids().iter().map(|id| id.0).collect();
        let bus_uids: Vec<Option<String>> =
            lowered.buses().iter().map(|bus| bus.uid.clone()).collect();
        let bus_kv: Vec<f64> = lowered
            .buses()
            .iter()
            .map(|bus| {
                if bus.base_kv.is_finite() {
                    bus.base_kv
                } else {
                    0.0
                }
            })
            .collect();
        let bus_area: Vec<usize> = lowered.buses().iter().map(|bus| bus.area).collect();
        if !operators
            .bus_ids()
            .iter()
            .copied()
            .eq(lowered.buses().iter().map(|b| b.id))
            || demand.len() != n
        {
            return Err(invalid(
                "PowerIO's indexed view and DC operators disagree on bus order",
            ));
        }
        let live: Vec<bool> = lowered
            .buses()
            .iter()
            .map(|b| b.kind != powerio::BusType::Isolated)
            .collect();
        let labels = view.calc_island_labels();
        if live
            .iter()
            .enumerate()
            .any(|(i, &on)| on && labels[i] != labels[ref_bus])
        {
            return Err(invalid(
                "select one energized AC island before building the DC model",
            ));
        }
        if demand
            .iter()
            .chain(&hvdc)
            .chain(&hvdc_reactive)
            .chain(&shunt_conductance)
            .chain(&gen_pg)
            .chain(&b)
            .chain(&flow_offset)
            .any(|p| !p.is_finite())
        {
            return Err(invalid("nonfinite DC injection or branch coefficient"));
        }
        let diagnostics = instance.hvdc_diagnostics();
        let mut preparation = PrepareReport {
            reference_bus: bus_ids[ref_bus],
            buses: source.buses().len(),
            notes: diagnostics
                .iter()
                .map(|d| format!("{} {}", d.code(), d.message()))
                .collect(),
            ..PrepareReport::default()
        };
        // A finite resistor still carries AC current. Keep its column and
        // identity, but never imply that it provides a path for DC transfer.
        for (e, &slope) in b.iter().enumerate() {
            if slope == 0. {
                let row = rows[e];
                let branch = &lowered.branches()[row];
                preparation.notes.push(format!(
                    "Branch row {row} between buses {} and {} has zero DC slope. It carries no DC transfer. Check island connectivity using nonzero slopes or evaluate AC terminal powers",
                    branch.from, branch.to,
                ));
            }
        }
        let dc_links = dc_links(&lowered, &view, &gen_ids);

        Ok(DcModel {
            source: source.clone(),
            n_source_buses: source.buses().len(),
            transformer_3w_windings,
            winding_rows,
            switch_rows: Vec::new(),
            n,
            m,
            k: gen_bus.len(),
            br_from,
            br_to,
            b,
            sw: vec![1.0; m],
            flow_offset,
            rate,
            demand,
            hvdc,
            hvdc_reactive,
            shunt_conductance,
            gen_bus,
            gen_pg,
            ref_bus,
            base_mva,
            bus_ids,
            bus_uids,
            bus_kv,
            bus_area,
            branch_ids,
            branch_uids,
            branch_source_rows,
            branch_identities: operators.branch_identities().to_vec(),
            gen_ids,
            gen_source_rows,
            live,
            gen_synthetic,
            dc_links,
            origin: None,
            preparation,
            diagnostics,
            formula,
            nominal_ratios,
            scaled: false,
            identities: std::sync::OnceLock::new(),
            equipment: std::sync::OnceLock::new(),
            network: lowered,
        })
    }
}

fn check_isolated(view: &IndexedNetwork<'_>) -> Result<()> {
    let lowered = view.network();
    // A supplied instance can retain energized devices on buses its
    // specifications mark isolated. Including those rows in the balancing
    // totals would assign their injection to the reference island.
    if lowered
        .buses()
        .iter()
        .any(|bus| bus.kind == powerio::BusType::Isolated)
    {
        let require_live = |bus: powerio::BusId, kind: &str, row: usize| -> Result<()> {
            if view
                .bus_index(bus)
                .is_some_and(|i| lowered.buses()[i].kind == powerio::BusType::Isolated)
            {
                return Err(invalid(format!(
                        "active {kind} row {row} names isolated bus {bus}. Prepare the network or take the equipment out of service"
                    )));
            }
            Ok(())
        };
        for (row, branch) in view.in_service_branches() {
            require_live(branch.from, "branch", row)?;
            require_live(branch.to, "branch", row)?;
        }
        for (row, g) in view.in_service_gens() {
            require_live(g.bus, "generator", row)?;
        }
        for (row, l) in lowered
            .loads()
            .iter()
            .enumerate()
            .filter(|(_, l)| l.in_service)
        {
            require_live(l.bus, "load", row)?;
        }
        for (row, s) in lowered
            .shunts()
            .iter()
            .enumerate()
            .filter(|(_, s)| s.in_service)
        {
            require_live(s.bus, "shunt", row)?;
        }
    }
    Ok(())
}

/// The projected generator and bus indices of an HVDC line.
/// Retained inactive terminals contribute only a bus index.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DcLink {
    /// Zero-based source HVDC row.
    pub source_row: usize,
    pub machines: Vec<u32>,
    pub buses: Vec<u32>,
}

fn dc_links(
    lowered: &BalancedNetwork,
    view: &IndexedNetwork<'_>,
    gen_ids: &[usize],
) -> Vec<DcLink> {
    let dense: HashMap<usize, u32> = gen_ids
        .iter()
        .enumerate()
        .map(|(j, &id)| (id - 1, j as u32))
        .collect();
    let mut links: Vec<DcLink> = Vec::new();
    let mut slots = HashMap::new();
    for (row, g) in lowered.generators().iter().enumerate() {
        let Some(source) = devices::link(g) else {
            continue;
        };
        let link = *slots.entry(source).or_insert_with(|| {
            links.push(DcLink {
                source_row: source,
                ..DcLink::default()
            });
            links.len() - 1
        });
        if let Some(bus) = view.bus_index(g.bus) {
            links[link].buses.push(bus as u32);
        }
        if let Some(&j) = dense.get(&row) {
            links[link].machines.push(j);
        }
    }
    links
}

#[cfg(test)]
mod tests;
