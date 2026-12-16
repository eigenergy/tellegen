//! The dense AC model: the DC model's bus and branch order, with every
//! branch's pi model, the voltage dependent loads, the in-service shunts, the
//! generators' reactive limits and voltage setpoints, and the voltage each
//! bus holds in the base case.
//!
//! Every array follows [`DcModel`]'s dense order, so a dense branch or
//! generator index means the same element on both bases and a resolved
//! contingency case indexes either. Quantities are per unit on the system
//! base and angles are radians.

use crate::contingency::list::resolve::load_components;
use crate::contingency::{devices, equipment};
use powerio::{BalancedNetwork, BusType};

use crate::contingency::error::{invalid, unsupported, Result};
use crate::contingency::model::DcModel;
pub use crate::contingency::monitor::Rating;
pub use crate::contingency::pi::C;
use crate::contingency::pi::{case_voltages, pi_branches, radians, zero_z_lines};
pub use crate::contingency::pi::{AcBranches, Correction, PairwiseCorrection};

/// How a bus's second equation is closed in the base case.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BusRole {
    /// Reactive power balance; the voltage magnitude is free.
    Pq,
    /// The bus's machines hold the voltage magnitude of dense bus `bus` at
    /// `vs` (the bus itself under local regulation, another bus under remote
    /// regulation); their reactive output is free.
    Pv { bus: u32, vs: f64 },
    /// The reference bus: angle and magnitude fixed, active and reactive
    /// output free.
    Ref { vs: f64, va: f64 },
    /// A bus the source marks isolated: frozen at its case voltage, out of
    /// every equation.
    Isolated,
}

/// Per-bus data, dense bus order.
#[derive(Clone, Debug)]
pub struct AcBuses {
    /// Active load at one per unit voltage, split by voltage dependence:
    /// constant power, constant current, constant impedance. The load at
    /// voltage `V` is `p[0] + p[1] V + p[2] V^2`.
    pub p_load: Vec<[f64; 3]>,
    /// Reactive load, split the same way.
    pub q_load: Vec<[f64; 3]>,
    /// In-service shunt admittance to ground, `gs + j bs` (a positive `bs`
    /// injects reactive power). Switched shunts enter at their stated
    /// susceptance, and in-service self loops are folded in.
    pub gs: Vec<f64>,
    pub bs: Vec<f64>,
    /// Normal voltage band.
    pub vmin: Vec<f64>,
    pub vmax: Vec<f64>,
    /// Emergency voltage band, the normal band where the source states none.
    pub evlo: Vec<f64>,
    pub evhi: Vec<f64>,
    /// The case's own voltages, the default starting point.
    pub vm0: Vec<f64>,
    pub va0: Vec<f64>,
    /// How each bus closes its second equation in the base case.
    pub role: Vec<BusRole>,
    /// Base voltage, kV; zero where the source states none.
    pub base_kv: Vec<f64>,
}

/// Buses joined by zero-impedance lines, the
/// groups PSS/E solves as one bus. The AC model keeps every such branch at
/// its stated reactance; the groups decide only who regulates: one voltage
/// per group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZeroZ {
    /// Per dense bus, its group's label (a bus of the group, the same for
    /// every bus of it); the bus itself when no zero-impedance line touches
    /// it.
    pub label: Vec<u32>,
    /// The buses of each group of more than one bus, ascending, keyed by
    /// label.
    pub groups: std::collections::BTreeMap<u32, Vec<u32>>,
    /// Per dense branch, whether it is a zero-impedance line.
    pub line: Vec<bool>,
}

impl ZeroZ {
    /// Keep each tie's identity, but group only the ones initially closed.
    pub(crate) fn of(dc: &DcModel) -> ZeroZ {
        let lines = zero_z_lines(dc);
        let joined: Vec<_> = lines
            .iter()
            .zip(&dc.sw)
            .map(|(&tie, &s)| tie && s == 1.)
            .collect();
        let mut groups = ZeroZ::build(dc.n, &dc.br_from, &dc.br_to, &joined);
        groups.line = lines;
        groups
    }

    /// The groups the in-service dense branches flagged in `zero_z` join.
    pub(crate) fn build(n: usize, from: &[usize], to: &[usize], zero_z: &[bool]) -> ZeroZ {
        let label: Vec<u32> = crate::contingency::bridges::components(n, from, to, zero_z)
            .into_iter()
            .map(|v| v as u32)
            .collect();
        let mut groups: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
        for (k, &l) in label.iter().enumerate() {
            groups.entry(l).or_default().push(k as u32);
        }
        groups.retain(|_, buses| buses.len() > 1);
        ZeroZ {
            label,
            groups,
            line: zero_z.to_vec(),
        }
    }

    /// The group labels with the dense branches `closed` leaves in service,
    /// labelled as for the intact network.
    pub fn labels_with(&self, from: &[usize], to: &[usize], closed: &[bool]) -> Vec<u32> {
        let joined: Vec<bool> = self
            .line
            .iter()
            .zip(closed)
            .map(|(&z, &c)| z && c)
            .collect();
        crate::contingency::bridges::components(self.label.len(), from, to, &joined)
            .into_iter()
            .map(|v| v as u32)
            .collect()
    }

    /// The label of dense bus `k`'s group.
    pub fn label(&self, k: usize) -> u32 {
        self.label[k]
    }

    /// Every bus of dense bus `k`'s group, `k` included; empty when no
    /// zero-impedance line touches it.
    pub fn buses(&self, k: usize) -> &[u32] {
        self.groups
            .get(&self.label[k])
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// Per-machine data. The machine table is the DC model's in-service
/// machines in its dense order ([`DcModel::gen_bus`]), then the machines the
/// network states out of service, in row order, which a contingency
/// can return to service ([`AcGens::online`]). An index below
/// `online` is the DC model's dense generator index too.
#[derive(Clone, Debug)]
pub struct AcGens {
    /// Machines in service in the base case: the first `online` of the
    /// table.
    pub online: usize,
    /// Dense bus of each machine.
    pub bus: Vec<usize>,
    /// Row of each machine in the lowered network's generator table.
    pub rows: Vec<usize>,
    /// The machines in the table in their rows' order, which is the order
    /// used for the first voltage setpoint in a PSS/E case.
    pub by_row: Vec<usize>,
    /// Whether preparation added this converter or compensator (see
    /// [`DcModel::gen_synthetic`]).
    pub synthetic: Vec<bool>,
    /// Stated active output per unit: the dispatch a machine out of service
    /// returns at.
    pub pg: Vec<f64>,
    /// Stated reactive output: the fixed output of a machine that does not
    /// regulate, the starting split of one that does.
    pub qg: Vec<f64>,
    pub qmin: Vec<f64>,
    pub qmax: Vec<f64>,
    /// Voltage setpoint, per unit.
    pub vs: Vec<f64>,
    /// Dense bus whose voltage the machine regulates, or `u32::MAX` for a
    /// machine with regulation off or at a bus that cannot hold a voltage.
    pub regulates: Vec<u32>,
    /// PSS/E's `RMPCT`: the machine's percent of the reactive output that
    /// holds the voltage it regulates, among every machine regulating it
    /// (100 where the source states none).
    pub rmpct: Vec<f64>,
    /// Machine base, MVA: what a PSS/E plant scheduling no active output
    /// splits its part among its machines by (100 where none is stated).
    pub mbase: Vec<f64>,
    /// The voltage the machine would hold were its plant its group's
    /// leader: the dense bus and the setpoint. Its regulated bus at its
    /// setpoint, or its own terminal at its case voltage when the
    /// regulated bus is isolated or lies in the reference bus's group while
    /// the machine does not; `(u32::MAX, 0)` for a machine that does not
    /// regulate.
    pub target: Vec<(u32, f64)>,
    /// The dense bus whose voltage equation carries the group the machine
    /// shares in the base case: its group's leader, or the reference bus for
    /// the reference bus's group; `u32::MAX` for a machine sharing none.
    pub lead: Vec<u32>,
}

/// A reactive range, per unit, at or below which a machine has none.
pub(crate) const NO_RANGE: f64 = 1e-9;

/// An offline machine whose regulating group has no leader in service.
pub(crate) const ORPHAN: u32 = u32::MAX - 1;

impl AcGens {
    /// Machines in the table, in service or not.
    pub fn len(&self) -> usize {
        self.bus.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bus.is_empty()
    }

    /// The machine at row `row` of the lowered network's generator table,
    /// when the table holds it.
    pub fn at_row(&self, row: usize) -> Option<usize> {
        self.by_row
            .binary_search_by_key(&row, |&j| self.rows[j])
            .ok()
            .map(|i| self.by_row[i])
    }

    /// Whether machine `j` has no reactive range: it gives one output.
    pub(crate) fn fixed(&self, j: usize) -> bool {
        self.qmax[j] - self.qmin[j] <= NO_RANGE
    }

    /// The output machine `j` gives when it shares no group: its one output
    /// when it regulates with no reactive range, its stated output
    /// otherwise.
    pub fn fixed_output(&self, j: usize) -> f64 {
        if self.regulates[j] != u32::MAX && self.fixed(j) {
            self.qmax[j]
        } else {
            self.qg[j]
        }
    }

    /// What machine `j` weighs in its group: its `RMPCT` when the group
    /// shares by `RMPCT`, its reactive range otherwise.
    pub(crate) fn weight(&self, j: usize, by_rmpct: bool) -> f64 {
        if by_rmpct {
            if self.rmpct[j] > 0.0 {
                self.rmpct[j]
            } else {
                0.0
            }
        } else {
            (self.qmax[j] - self.qmin[j]).max(0.0)
        }
    }
}

/// A switched shunt under voltage control.
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchedShunt {
    /// Row in the lowered network's shunt table.
    pub row: u32,
    /// Dense bus the shunt connects to, and the bus whose voltage it watches.
    pub bus: u32,
    pub control_bus: u32,
    /// The voltage band it holds the watched bus in.
    pub vlow: f64,
    pub vhigh: f64,
    /// Continuous adjustment within `[bmin, bmax]`, or discrete steps between
    /// `positions`.
    pub continuous: bool,
    /// Every susceptance the blocks reach switched in order, per unit,
    /// ascending: capacitor blocks add up from zero, reactor blocks down.
    pub positions: Vec<f64>,
    pub bmin: f64,
    pub bmax: f64,
    /// The stated susceptance, per unit.
    pub b0: f64,
}

/// What a regulating transformer holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TapTarget {
    /// An LTC: the voltage of dense bus `bus` inside `[low, high]`, by its
    /// tap ratio. `rises` says which way the ratio acts on that bus: raising
    /// the tap raises a bus on the tapped (from) side and lowers one on the
    /// other. A bus at neither end lies on the side its control states
    /// (PSS/E's `CONT` sign, powerio's `controlled_bus_on_winding_side`).
    Voltage {
        bus: u32,
        low: f64,
        high: f64,
        rises: bool,
    },
    /// A phase shifter: the active power entering its from end inside
    /// `[low, high]`, per unit, by its shift.
    Flow { low: f64, high: f64 },
}

/// A regulating transformer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapControl {
    /// Dense branch.
    pub branch: u32,
    pub target: TapTarget,
    /// Limits on the tap ratio (an LTC) or the shift in radians (a phase
    /// shifter).
    pub min: f64,
    pub max: f64,
    /// One tap position, `0` for continuous adjustment.
    pub step: f64,
}

/// Which controls a case's own solution parameters enable (PSS/E `ACTAPS`,
/// `PHSHFT`, `SWSHNT`), `None` where it states nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaseControls {
    pub taps: Option<bool>,
    pub phase_shifters: Option<bool>,
    pub switched_shunts: Option<bool>,
}

/// A network ready for AC power flow: the DC model plus the AC data in its
/// dense order.
#[derive(Clone, Debug)]
pub struct AcModel {
    // Dense arrays are meaningful within one prepared study and its clones.
    pub(crate) study: std::sync::Arc<()>,
    /// Branches present when regulator groups and the base topology were built.
    pub(crate) initial_closed: Vec<bool>,
    pub dc: DcModel,
    /// Buses of the source network before three winding transformers were
    /// lowered; a dense bus at or past this index is a transformer star point.
    pub n_source_buses: usize,
    pub branches: AcBranches,
    pub buses: AcBuses,
    pub gens: AcGens,
    /// Buses joined by zero-impedance lines.
    pub zero_z: ZeroZ,
    /// Whether machines regulating one group share its reactive output in
    /// proportion to their `RMPCT` (a PSS/E source) or to their
    /// reactive ranges (MATPOWER's rule, every other source).
    pub share_by_rmpct: bool,
    /// Regulated groups (a bus, or the buses zero-impedance lines join) whose
    /// voltage machines at more than one bus share.
    pub shared_regulation: usize,
    /// Switched shunts under voltage control.
    pub switched_shunts: Vec<SwitchedShunt>,
    /// LTCs and phase shifters with control enabled.
    pub tap_controls: Vec<TapControl>,
    pub case_controls: CaseControls,
}

// AC connectivity includes a purely resistive link, even though its
// angle coefficient in the DC approximation is zero.
fn closed_branches(dc: &DcModel) -> Result<Vec<bool>> {
    dc.validate_switches()?;
    if dc.live.len() != dc.n
        || dc.bus_ids.len() != dc.n
        || dc.ref_bus >= dc.n
        || !dc.live[dc.ref_bus]
        || dc.br_from.len() != dc.m
        || dc.br_to.len() != dc.m
    {
        return Err(invalid("invalid AC bus or branch table"));
    }
    let closed: Vec<_> = dc.sw.iter().map(|&s| s == 1.).collect();
    for (e, &on) in closed.iter().enumerate() {
        for k in [dc.br_from[e], dc.br_to[e]] {
            if k >= dc.n || (on && !dc.live[k]) {
                return Err(invalid(format!("invalid AC endpoint on branch column {e}")));
            }
        }
    }
    let groups = crate::contingency::bridges::components(dc.n, &dc.br_from, &dc.br_to, &closed);
    if let Some(k) = (0..dc.n).find(|&k| dc.live[k] && groups[k] != groups[dc.ref_bus]) {
        return Err(invalid(format!(
            "energized bus {} has no closed AC path to the reference",
            dc.bus_ids[k]
        )));
    }
    Ok(closed)
}

impl AcModel {
    /// Build from the complete PowerIO module and retain import findings.
    pub fn from_module(
        module: &powerio::PioModule<BalancedNetwork>,
        options: &crate::contingency::Prepare,
    ) -> Result<Self> {
        let dc = DcModel::from_module(module, options)?;
        Self::from_dc(dc.n_source_buses, dc)
    }

    /// Three-winding branch ratings apply only at the physical terminal.
    /// Both terminals are rated for an ordinary branch.
    pub fn rated_flow(&self, e: usize, from: f64, to: f64) -> f64 {
        if self.is_star_bus(self.dc.br_to[e]) {
            from
        } else {
            from.max(to)
        }
    }
    /// Build the AC model of a balanced network on the DC model's dense
    /// order.
    pub fn from_network(source: &BalancedNetwork) -> Result<AcModel> {
        Self::prepared(source, &crate::contingency::prepare::Prepare::default())
    }

    /// Build the AC model of `source` prepared under `options`.
    pub fn prepared(
        source: &BalancedNetwork,
        options: &crate::contingency::prepare::Prepare,
    ) -> Result<AcModel> {
        let dc = DcModel::prepared(source, options)?;
        Self::from_dc(dc.n_source_buses, dc)
    }

    pub(crate) fn check_switches(&self) -> Result<()> {
        self.dc.validate_switches()?;
        if !self
            .dc
            .sw
            .iter()
            .map(|&s| s == 1.)
            .eq(self.initial_closed.iter().copied())
        {
            return Err(invalid(
                "rebuild the AC model after changing its initial switch states",
            ));
        }
        Ok(())
    }

    /// Build the AC model over an existing DC model of a network whose source
    /// bus table has `n_source_buses` rows. Set `dc.sw` before construction.
    /// All energized buses need a closed electrical path to the reference.
    pub fn from_dc(n_source_buses: usize, dc: DcModel) -> Result<AcModel> {
        if n_source_buses != dc.n_source_buses {
            return Err(invalid("source bus count differs from the DC model"));
        }
        let initial_closed = closed_branches(&dc)?;
        let net = &dc.network;
        reject_unsupported_ac_elements(net)?;
        let normalized = net.is_normalized();
        let base = if normalized { 1.0 } else { dc.base_mva };
        let index: std::collections::HashMap<_, _> = net
            .buses()
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id, i))
            .collect();
        let dense = |id: powerio::BusId, what: &str| {
            index
                .get(&id)
                .copied()
                .ok_or_else(|| invalid(format!("{what} names unknown bus {id}")))
        };

        let zero_z = ZeroZ::of(&dc);
        let br = pi_branches(&dc)?;

        // Buses: loads, shunts, bands, case voltages.
        let n = dc.n;
        let mut p_load = vec![[0.0; 3]; n];
        let mut q_load = vec![[0.0; 3]; n];
        for load in net.loads().iter().filter(|l| l.in_service) {
            let k = dense(load.bus, "a load")?;
            let (p, q) = load_components(load)?;
            for c in 0..3 {
                p_load[k][c] += p[c] / base;
                q_load[k][c] += q[c] / base;
            }
        }
        // Projected terminals are already generators. Direct instances
        // retain their own choice of fixed terminal power or no transfer.
        for k in 0..n {
            p_load[k][0] -= dc.hvdc[k];
            q_load[k][0] -= dc.hvdc_reactive[k];
        }
        if p_load
            .iter()
            .chain(&q_load)
            .flatten()
            .any(|x| !x.is_finite())
        {
            return Err(invalid("nonfinite AC load coefficient"));
        }
        let (gs, bs) = (br.gs.clone(), br.bs.clone());
        let buses = net.buses();
        let vmin: Vec<f64> = buses.iter().map(|b| b.vmin).collect();
        let vmax: Vec<f64> = buses.iter().map(|b| b.vmax).collect();
        let evlo: Vec<f64> = buses.iter().map(|b| b.evlo.unwrap_or(b.vmin)).collect();
        let evhi: Vec<f64> = buses.iter().map(|b| b.evhi.unwrap_or(b.vmax)).collect();
        let base_kv = dc.bus_kv.clone();
        let (vm0, va0) = case_voltages(net);

        // Machines: the DC model's in-service ones in its order, then the
        // ones out of service at a bus of the network, in row order. A
        // machine preparation added is always in service.
        let gen_rows = net.generators();
        let mut rows: Vec<usize> = dc.gen_ids.iter().map(|&id| id - 1).collect();
        let mut bus: Vec<usize> = dc.gen_bus.clone();
        for (row, generator) in gen_rows.iter().enumerate() {
            if generator.in_service || devices::is_synthetic(generator) {
                continue;
            }
            if let Some(&k) = index.get(&generator.bus) {
                rows.push(row);
                bus.push(k);
            }
        }
        let k = rows.len();
        let mut by_row: Vec<usize> = (0..k).collect();
        by_row.sort_by_key(|&j| rows[j]);
        let mut synthetic = dc.gen_synthetic.clone();
        synthetic.resize(k, false);
        let mut gens = AcGens {
            online: dc.k,
            pg: rows.iter().map(|&row| gen_rows[row].pg / base).collect(),
            bus,
            rows,
            by_row,
            synthetic,
            qg: Vec::with_capacity(k),
            qmin: Vec::with_capacity(k),
            qmax: Vec::with_capacity(k),
            vs: Vec::with_capacity(k),
            regulates: Vec::with_capacity(k),
            rmpct: Vec::with_capacity(k),
            mbase: Vec::with_capacity(k),
            target: Vec::new(),
            lead: Vec::new(),
        };
        let share_by_rmpct = matches!(
            net.source_format(),
            powerio::SourceFormat::Psse | powerio::SourceFormat::PsseRawx
        );
        let rmpct = devices::shares(net);
        for j in 0..k {
            let generator = &gen_rows[gens.rows[j]];
            gens.rmpct.push(
                generator
                    .uid
                    .as_deref()
                    .and_then(|uid| rmpct.get(uid).copied())
                    .unwrap_or(devices::DEFAULT_SHARE),
            );
            gens.mbase
                .push(if generator.mbase > 0.0 && generator.mbase.is_finite() {
                    generator.mbase
                } else {
                    100.0
                });
            if !generator.qg.is_finite()
                || generator.qmin.is_nan()
                || generator.qmax.is_nan()
                || generator.qmin == f64::INFINITY
                || generator.qmax == f64::NEG_INFINITY
                || generator.qmin > generator.qmax
            {
                return Err(invalid(format!(
                    "generator row {} has invalid reactive output or limits",
                    gens.rows[j] + 1
                )));
            }
            gens.qg.push(generator.qg / base);
            let (lo, hi) = (generator.qmin / base, generator.qmax / base);
            gens.qmin.push(if lo.is_finite() {
                lo
            } else {
                f64::NEG_INFINITY
            });
            gens.qmax
                .push(if hi.is_finite() { hi } else { f64::INFINITY });
            gens.vs
                .push(if generator.vg > 0.0 && generator.vg.is_finite() {
                    generator.vg
                } else {
                    1.0
                });
            let own = gens.bus[j];
            let regulates = match buses[own].kind {
                BusType::Pv | BusType::Ref if generator.voltage_regulation_on => {
                    match generator.regulated_bus {
                        Some(remote) if remote != generator.bus => {
                            dense(remote, "a generator's regulated bus")? as u32
                        }
                        _ => own as u32,
                    }
                }
                _ => u32::MAX,
            };
            gens.regulates.push(regulates);
        }

        let switched_shunts = switched_shunts(net, &index, base)?;
        let tap_controls = tap_controls(&dc, &index, base);
        let case_controls = net
            .solver()
            .as_ref()
            .map(|p| CaseControls {
                taps: p.adjust_taps,
                phase_shifters: p.adjust_phase_shift,
                switched_shunts: p.adjust_switched_shunt,
            })
            .unwrap_or_default();
        let isolated: Vec<bool> = buses.iter().map(|b| b.kind == BusType::Isolated).collect();
        let regulation = assign_roles(&dc, &gens, &vm0, &va0, &isolated, &zero_z, share_by_rmpct);
        gens.target = regulation.target;
        gens.lead = regulation.lead;
        let (role, shared_regulation) = (regulation.role, regulation.shared);
        Ok(AcModel {
            study: std::sync::Arc::new(()),
            initial_closed,
            n_source_buses,
            branches: br,
            buses: AcBuses {
                p_load,
                q_load,
                gs,
                bs,
                vmin,
                vmax,
                evlo,
                evhi,
                vm0,
                va0,
                role,
                base_kv,
            },
            gens,
            zero_z,
            share_by_rmpct,
            shared_regulation,
            switched_shunts,
            tap_controls,
            case_controls,
            dc,
        })
    }

    /// Whether dense bus `k` is the star point of a lowered three winding
    /// transformer.
    pub fn is_star_bus(&self, k: usize) -> bool {
        k >= self.n_source_buses
    }
}

/// Every in-service switched shunt under voltage control, with the
/// susceptance positions its blocks reach.
fn switched_shunts(
    net: &BalancedNetwork,
    index: &std::collections::HashMap<powerio::BusId, usize>,
    base: f64,
) -> Result<Vec<SwitchedShunt>> {
    let mut out = Vec::new();
    for (row, shunt) in net.shunts().iter().enumerate() {
        let Some(control) = &shunt.control else {
            continue;
        };
        let Some(continuous) = voltage_control(shunt, control.mode) else {
            continue;
        };
        if !shunt.in_service {
            continue;
        }
        let Some(&bus) = index.get(&shunt.bus) else {
            continue;
        };
        let control_bus = match control.control_bus {
            Some(id) => match index.get(&id) {
                Some(&k) => k,
                None => continue,
            },
            None => bus,
        };
        // Capacitor blocks switch in from zero upward, reactor blocks downward,
        // each in the order the source lists them.
        let mut positions = vec![0.0];
        for sign in [1.0, -1.0] {
            let mut total = 0.0;
            for block in control.blocks.iter().filter(|b| b.b * sign > 0.0) {
                for _ in 0..block.steps {
                    total += block.b / base;
                    positions.push(total);
                }
            }
        }
        positions.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        positions.dedup();
        let b0 = shunt.b / base;
        let bmin = positions[0].min(b0);
        let bmax = positions[positions.len() - 1].max(b0);
        if bmax - bmin <= 0.0 || control.vhigh < control.vlow {
            continue;
        }
        out.push(SwitchedShunt {
            row: row as u32,
            bus: bus as u32,
            control_bus: control_bus as u32,
            vlow: control.vlow,
            vhigh: control.vhigh,
            continuous,
            positions,
            bmin,
            bmax,
            b0,
        });
    }
    Ok(out)
}

/// A continuous or stepped voltage control. Other modes stay fixed.
fn voltage_control(shunt: &powerio::Shunt, mode: powerio::SwitchedShuntMode) -> Option<bool> {
    use powerio::SwitchedShuntMode;
    if equipment::non_voltage_mode(shunt).is_some() {
        return None;
    }
    match mode {
        SwitchedShuntMode::Locked => None,
        SwitchedShuntMode::Continuous => Some(true),
        _ => Some(false),
    }
}

/// PowerIO expresses ratio bounds in the same units as the branch tap.
/// Each star leg retains the control of its own physical winding.
fn tap_controls(
    dc: &DcModel,
    index: &std::collections::HashMap<powerio::BusId, usize>,
    base: f64,
) -> Vec<TapControl> {
    use powerio::TransformerControlMode;
    let rows = dc.network.branches();
    let mut out = Vec::new();
    for (e, &id) in dc.branch_ids.iter().enumerate() {
        let Some(control) = &rows[id - 1].control else {
            continue;
        };
        if !control.enabled {
            continue;
        }
        let steps = control.ntp.saturating_sub(1);
        let (target, min, max) = match control.mode {
            TransformerControlMode::Voltage => {
                let Some(&bus) = control.controlled_bus.and_then(|b| index.get(&b)) else {
                    continue;
                };
                let rises = if bus == dc.br_from[e] {
                    true
                } else if bus == dc.br_to[e] {
                    false
                } else {
                    control.controlled_bus_on_winding_side
                };
                (
                    TapTarget::Voltage {
                        bus: bus as u32,
                        low: control.band_min,
                        high: control.band_max,
                        rises,
                    },
                    control.tap_min,
                    control.tap_max,
                )
            }
            TransformerControlMode::ActiveFlow => (
                TapTarget::Flow {
                    low: control.band_min / base,
                    high: control.band_max / base,
                },
                radians(&dc.network, control.tap_min),
                radians(&dc.network, control.tap_max),
            ),
            _ => continue,
        };
        let (min, max) = (min.min(max), min.max(max));
        // A range that is empty or not a number controls nothing.
        if max.partial_cmp(&min) != Some(std::cmp::Ordering::Greater) {
            continue;
        }
        let step = if steps > 0 && matches!(target, TapTarget::Voltage { .. }) {
            (max - min) / f64::from(steps)
        } else {
            0.0
        };
        out.push(TapControl {
            branch: e as u32,
            target,
            min,
            max,
            step,
        });
    }
    out
}

/// How the base case regulates: each bus's role, each machine's target and
/// lead (see [`AcGens`]), and the count of shared groups.
struct Regulation {
    role: Vec<BusRole>,
    target: Vec<(u32, f64)>,
    lead: Vec<u32>,
    shared: usize,
}

/// Decide how each bus closes its second equation, and which group each
/// regulating machine shares.
///
/// The reference bus holds its own angle and magnitude. Machines that
/// regulate a bus regulate its group: the bus alone, or every bus
/// zero-impedance lines join it to (`zero_z`), which PSS/E solves as one
/// bus. The machines at one bus that regulate a group are a plant. One
/// plant, the group's leader, holds the bus it regulates at its setpoint
/// (its first machine's), so the group carries one held voltage and the
/// Jacobian stays nonsingular; a group whose plants state different
/// setpoints holds the leader's, except under `by_rmpct`, where it holds
/// the setpoint of the first machine listed with a reactive range
/// ([`first_setpoints`]). Under
/// `by_rmpct` (a PSS/E source) the leader is the plant with the largest
/// `RMPCT`, then the one on the bus it regulates, then the one at the
/// lowest bus; otherwise the plant on the bus it regulates, then the one
/// with the widest reactive range, then the lowest bus. Every other plant
/// regulating the group balances reactive power at the output the group's
/// share gives it ([`AcGens::lead`] names the leader each machine shares
/// with).
///
/// A machine whose regulated bus is isolated, or lies in the reference
/// bus's group while the machine does not, regulates its own terminal at
/// its case voltage, so the base case keeps its stated state. The reference
/// bus leads its own group: a plant in it shares the reference bus's output.
fn assign_roles(
    dc: &DcModel,
    gens: &AcGens,
    vm0: &[f64],
    va0: &[f64],
    isolated: &[bool],
    zero_z: &ZeroZ,
    by_rmpct: bool,
) -> Regulation {
    let n = dc.n;
    let mut role: Vec<BusRole> = isolated
        .iter()
        .map(|&iso| if iso { BusRole::Isolated } else { BusRole::Pq })
        .collect();
    let ref_bus = dc.ref_bus;
    let ref_vs = dc
        .gen_bus
        .iter()
        .zip(&gens.regulates)
        .zip(&gens.vs)
        .find(|((&bus, &reg), _)| bus == ref_bus && reg == ref_bus as u32)
        .map(|(_, &vs)| vs)
        .unwrap_or(vm0[ref_bus]);
    role[ref_bus] = BusRole::Ref {
        vs: ref_vs,
        va: va0[ref_bus],
    };
    let ref_group = zero_z.label(ref_bus);

    // Each machine's target, a machine out of service included: the one it
    // holds when a contingency returns it.
    let k = gens.regulates.len();
    let online = gens.online;
    let mut target = vec![(u32::MAX, 0.0); k];
    for (j, &reg) in gens.regulates.iter().enumerate() {
        let at = gens.bus[j];
        if reg == u32::MAX || isolated[at] {
            continue;
        }
        let reg = reg as usize;
        target[j] =
            if isolated[reg] || (zero_z.label(reg) == ref_group && zero_z.label(at) != ref_group) {
                (at as u32, vm0[at])
            } else {
                (reg as u32, gens.vs[j])
            };
    }
    // A machine with no reactive range gives its one output and regulates
    // nothing, in a group where some machine in service has range: it
    // neither holds the group's voltage nor counts in its range. A group of
    // such machines alone keeps them, to hold its voltage when limits are
    // ignored.
    let shares = |target: &[(u32, f64)]| -> Vec<bool> {
        let mut ranged: std::collections::BTreeSet<u32> = Default::default();
        for (j, &(bus, _)) in target.iter().enumerate().take(online) {
            if bus != u32::MAX && !gens.fixed(j) {
                ranged.insert(zero_z.label(bus as usize));
            }
        }
        (0..k)
            .map(|j| {
                let bus = target[j].0;
                bus != u32::MAX && (!gens.fixed(j) || !ranged.contains(&zero_z.label(bus as usize)))
            })
            .collect()
    };
    // The plants in service per regulated group.
    let plants_of = |target: &[(u32, f64)], shares: &[bool]| {
        let mut groups: std::collections::BTreeMap<u32, Vec<Plant>> = Default::default();
        for j in (0..online).filter(|&j| shares[j]) {
            let at = gens.bus[j];
            let (bus, vs) = (target[j].0 as usize, target[j].1);
            let plants = groups.entry(zero_z.label(bus)).or_default();
            let weight = gens.weight(j, by_rmpct);
            match plants.iter_mut().find(|p| p.at == at as u32) {
                Some(plant) => plant.add(weight, by_rmpct),
                None => plants.push(Plant {
                    at: at as u32,
                    target: bus as u32,
                    vs,
                    weight,
                }),
            }
        }
        groups
    };
    let mut sharing = shares(&target);
    let mut groups = plants_of(&target, &sharing);
    let shared = groups.values().filter(|plants| plants.len() > 1).count();
    // Outside a PSS/E source, plants at several buses do not share a bus:
    // its leader holds it alone and every other plant holds its own
    // terminal at its case voltage, so the base case keeps its stated state.
    if !by_rmpct {
        for (&label, plants) in &groups {
            if label == ref_group || plants.len() < 2 {
                continue;
            }
            let Some(leader) = elect(plants, false, |_| true) else {
                continue;
            };
            for j in 0..k {
                let at = gens.bus[j];
                if sharing[j]
                    && at as u32 != leader.at
                    && zero_z.label(target[j].0 as usize) == label
                {
                    target[j] = (at as u32, vm0[at]);
                }
            }
        }
        sharing = shares(&target);
        groups = plants_of(&target, &sharing);
    }
    let mut leading = vec![false; n];
    leading[ref_bus] = true;
    let mut leader_of: std::collections::BTreeMap<u32, u32> = Default::default();
    let mut leaders = Vec::new();
    for (&label, plants) in &groups {
        if label == ref_group {
            leader_of.insert(label, ref_bus as u32);
            continue;
        }
        if let Some(p) = elect(plants, by_rmpct, |at| !leading[at as usize]) {
            leading[p.at as usize] = true;
            leader_of.insert(label, p.at);
            leaders.push(p);
        }
    }
    let lead: Vec<u32> = (0..k)
        .map(|j| {
            if !sharing[j] {
                return u32::MAX;
            }
            let Some(&lead) = leader_of.get(&zero_z.label(target[j].0 as usize)) else {
                // A machine out of service in a group no machine holds
                // leads one of its own when a contingency returns it.
                return if j >= online { ORPHAN } else { u32::MAX };
            };
            // Outside a PSS/E source no plant follows another: one that
            // does not hold its group gives its stated output.
            if by_rmpct || lead as usize == gens.bus[j] {
                lead
            } else {
                u32::MAX
            }
        })
        .collect();
    // A PSS/E source holds each group at the setpoint of the first machine
    // in service it lists with a reactive range, whichever plant leads.
    let first = by_rmpct.then(|| first_setpoints(gens, &lead, n, |j| j < online, |j| target[j].1));
    for p in leaders {
        let vs = first
            .as_ref()
            .and_then(|first| first[p.at as usize])
            .unwrap_or(p.vs);
        role[p.at as usize] = BusRole::Pv { bus: p.target, vs };
    }
    Regulation {
        role,
        target,
        lead,
        shared,
    }
}

/// The machines at one bus that regulate one group.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plant {
    /// The plant's bus.
    pub at: u32,
    /// The bus it holds and the setpoint it holds it at, its first
    /// machine's target.
    pub target: u32,
    pub vs: f64,
    /// What it weighs ([`AcGens::weight`]): its `RMPCT` when shares go by
    /// `RMPCT`, PSS/E stating it once per plant on each machine record (the
    /// largest of its machines'); its machines' total reactive range
    /// otherwise.
    pub weight: f64,
}

impl Plant {
    /// Count one more machine of weight `weight` in the plant.
    pub(crate) fn add(&mut self, weight: f64, by_rmpct: bool) {
        if by_rmpct {
            self.weight = self.weight.max(weight);
        } else {
            self.weight += weight;
        }
    }
}

/// The plant that holds a group's voltage among those `free` allows. Under
/// `by_rmpct`, the heaviest, then the one on the bus it regulates, then the
/// one at the lowest bus; otherwise the one on the bus it regulates, then
/// the heaviest, then the last listed (stable input order breaks the remaining tie).
pub(crate) fn elect(plants: &[Plant], by_rmpct: bool, free: impl Fn(u32) -> bool) -> Option<Plant> {
    let remote = |p: &Plant| p.at != p.target;
    let heavier = |a: &Plant, b: &Plant| {
        b.weight
            .partial_cmp(&a.weight)
            .unwrap_or(std::cmp::Ordering::Equal)
    };
    plants
        .iter()
        .enumerate()
        .filter(|(_, p)| free(p.at))
        .min_by(|(i, a), (k, b)| {
            if by_rmpct {
                heavier(a, b)
                    .then(remote(a).cmp(&remote(b)))
                    .then(a.at.cmp(&b.at))
            } else {
                remote(a).cmp(&remote(b)).then(heavier(a, b)).then(k.cmp(i))
            }
        })
        .map(|(_, p)| *p)
}

/// Per dense bus `l`, the setpoint the group `l` leads holds under `RMPCT`
/// sharing (a PSS/E source), whichever plant leads: that of the first
/// machine, in the order the source lists them ([`AcGens::by_row`]), that
/// shares the group (`lead[j] == l`), is
/// connected (`on`), and has a reactive range, read through `setpoint`;
/// `None` where no machine qualifies. Callers read it only at a bus that
/// holds a group's voltage: the reference bus keeps its own setpoint. The
/// key is the leader, the key the state shares a group's output by
/// in the current state. The model holds the base case's groups
/// by it and the state its groups now, so a contingency that removes the
/// first such machine, or splits its group, moves each group to the
/// setpoint a fresh model of the case gives it.
pub(crate) fn first_setpoints(
    gens: &AcGens,
    lead: &[u32],
    n: usize,
    on: impl Fn(usize) -> bool,
    setpoint: impl Fn(usize) -> f64,
) -> Vec<Option<f64>> {
    let mut first = vec![None; n];
    for &j in &gens.by_row {
        let l = lead[j] as usize;
        if l < n && first[l].is_none() && on(j) && !gens.fixed(j) {
            first[l] = Some(setpoint(j));
        }
    }
    first
}

/// Elements the AC power flow cannot represent, on top of the ones the DC
/// model already refuses: an in-service static var compensator.
fn reject_unsupported_ac_elements(network: &BalancedNetwork) -> Result<()> {
    let svcs = network
        .static_var_compensators()
        .iter()
        .filter(|s| s.in_service)
        .count();
    if svcs > 0 {
        return Err(unsupported(format!(
            "network contains {svcs} in-service static var compensator(s), which the AC power flow does not represent"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
