//! One browser study owns its prepared grid and solved base. A sweep and
//! subsequent detail requests use the same equipment rows and dispatch.

mod deck;
mod output;

use crate::{engine_err, ensure_input_text, install_panic_hook};
use deck::{Bound, Deck};
use output::{encode, Packet};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use tellegen::contingency::{
    ac::{
        AcBase, AcModel, AcScreenOptions, AcScreener, BringUp, CpfOptions, CpfPoint,
        PowerFlowReport,
    },
    engine::{BranchKey, DcSetup, Screener, Susceptance},
    report::{OutageStatus, ScreenOptions},
    Basis, BranchFilter, ContingencyList, DcModel, Note, Prepare,
};
use tellegen::{EngineError, ErrorCode};
use wasm_bindgen::prelude::*;

type Result<T> = std::result::Result<T, EngineError>;

fn invalid(message: impl ToString) -> EngineError {
    EngineError::new(ErrorCode::InvalidInput, message.to_string())
}

fn request_error(message: impl ToString) -> EngineError {
    EngineError::new(ErrorCode::InvalidRequest, message.to_string())
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Dc,
    Ac,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct AcSetup {
    prepare: Prepare,
    base: AcBase,
    pf: Option<tellegen::contingency::ac::PfOptions>,
}

type Fields = BTreeMap<String, serde_json::Value>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    mode: Mode,
    #[serde(default)]
    setup: Fields,
    #[serde(default)]
    options: Fields,
    #[serde(default)]
    basis: Basis,
    #[serde(default)]
    deck: Deck,
    #[serde(default)]
    outages: Fields,
}

// Some nested kernel options deliberately accept extension keys on the wire.
// A mistyped selection in a browser request would silently broaden the study.
fn nested(name: &str, value: &serde_json::Value) -> Result<()> {
    let Some(fields) = value.as_object() else {
        return Ok(());
    };
    let supported: &[&str] = match name {
        "prepare" => &[
            "merge",
            "island",
            "hvdc",
            "impedance_correction",
            "stated_outputs",
            "repair_switched_shunts",
        ],
        "merge" => &["kind", "threshold"],
        "island" => &["kind", "bus"],
        "base" => &["kind", "min_mva"],
        "monitor" => &["kv", "areas"],
        "kv" => &["low", "high"],
        "pf" => &[
            "tolerance",
            "max_iterations",
            "start",
            "q_limits",
            "q_switching",
            "controls",
            "step",
            "slack",
        ],
        "q_limits" => &["kind", "mismatch"],
        "controls" => &["switched_shunts", "taps", "phase_shifters"],
        "voltage" => &["kind", "low", "high"],
        "min_flow_change" => &["mva", "of_rating"],
        _ => return Ok(()),
    };
    for (key, child) in fields {
        if !supported.contains(&key.as_str()) {
            return Err(request_error(format!("unknown {name} option {key}")));
        }
        nested(key, child)?;
    }
    Ok(())
}

fn typed<T: DeserializeOwned>(fields: Fields, supported: &[&str]) -> Result<T> {
    if let Some(k) = fields.keys().find(|k| !supported.contains(&k.as_str())) {
        return Err(request_error(format!("unknown study option {k}")));
    }
    for (name, value) in &fields {
        nested(name, value)?;
    }
    serde_json::from_value(serde_json::Value::Object(fields.into_iter().collect()))
        .map_err(request_error)
}

enum Runner {
    Dc(Box<Screener>, ScreenOptions),
    Ac(Box<AcScreener>, AcScreenOptions),
}

struct Study {
    runner: Runner,
    list: Option<ContingencyList>,
    outages: BranchFilter,
    notes: Vec<Note>,
    total: usize,
    excluded: usize,
}

fn read_request<T: DeserializeOwned>(request_json: &str) -> Result<T> {
    if request_json.len() > 16 * 1024 * 1024 {
        return Err(request_error("study options and deck exceed 16 MiB"));
    }
    serde_json::from_str(request_json).map_err(request_error)
}

/// Parse a contingency file without resolving equipment or expanding subsystems.
#[wasm_bindgen]
pub fn parse_contingency_list(request_json: &str) -> std::result::Result<Vec<u8>, JsValue> {
    install_panic_hook();
    ensure_input_text(request_json)?;
    deck::parse_list(request_json)
        .and_then(|list| encode(&list))
        .map_err(engine_err)
}

impl Study {
    fn new(module_json: &str, request_json: &str) -> Result<Self> {
        let Request {
            mode,
            setup,
            options,
            basis,
            deck,
            outages,
        } = read_request(request_json)?;
        let outages: BranchFilter = typed(outages, &["kv", "areas"])?;
        let module = tellegen::ir::deserialize_module(module_json)
            .and_then(tellegen::ir::balanced_module)
            .map_err(invalid)?;
        let (runner, bound, available, remaining) = match mode {
            Mode::Dc => {
                let setup: DcSetup = typed(setup, &["prepare", "susceptance", "flows", "losses"])?;
                let mut opts: ScreenOptions = typed(
                    options,
                    &["threshold", "rating", "islands", "monitor", "flow_table"],
                )?;
                // Flow matrices are an explicit browser request, even for a monitor deck.
                opts.flow_table = Some(opts.flow_table.unwrap_or(false));
                let mut model = DcModel::from_module(&module, &setup.prepare)?;
                if setup.susceptance == Susceptance::Stated {
                    model.scale_to_stated_voltages()?;
                }
                let mut bound = deck.bind(&model)?;
                opts.monitored = bound.monitored.take();
                let mut solver = Screener::with_base(model, basis, setup.base)?;
                let available = solver.contingencies();
                let remaining = solver.restrict_outages(&outages)?;
                (
                    Runner::Dc(Box::new(solver), opts),
                    bound,
                    available,
                    remaining,
                )
            }
            Mode::Ac => {
                let setup: AcSetup = typed(setup, &["prepare", "base", "pf"])?;
                let explicit_voltage =
                    options.contains_key("voltage") || options.contains_key("max_voltage_change");
                let mut opts: AcScreenOptions = typed(
                    options,
                    &[
                        "threshold",
                        "islands",
                        "pf",
                        "base_rating",
                        "rating",
                        "voltage",
                        "max_voltage_change",
                        "line_loading",
                        "transformer_loading",
                        "monitor",
                        "min_flow_change",
                        "min_voltage_change",
                        "prefilter",
                    ],
                )?;
                let model = AcModel::from_module(&module, &setup.prepare)?;
                let mut bound = deck.bind(&model.dc)?;
                if explicit_voltage && bound.monitored.is_some() {
                    return Err(request_error(
                        "the monitor file defines AC voltage limits. Omit voltage and max_voltage_change",
                    ));
                }
                opts.monitored = bound.monitored.take();
                let mut solver = AcScreener::brought_up(
                    model,
                    basis,
                    setup.base,
                    setup.pf.as_ref().unwrap_or(&opts.pf),
                )
                .map_err(|e| e.error)?;
                let available = solver.contingencies();
                let remaining = solver.restrict_outages(&outages)?;
                (
                    Runner::Ac(Box::new(solver), opts),
                    bound,
                    available,
                    remaining,
                )
            }
        };
        let Bound { list, notes, .. } = bound;
        if !outages.is_empty() && list.is_some() {
            return Err(request_error(
                "outage filters apply only to an automatic branch sweep",
            ));
        }
        let total = list
            .as_ref()
            .map_or(remaining, |l| l.cases().len() + l.set.automatic.len());
        Ok(Self {
            runner,
            list,
            outages,
            notes,
            total,
            excluded: available - remaining,
        })
    }

    fn model(&self) -> &DcModel {
        match &self.runner {
            Runner::Dc(s, _) => s.model(),
            Runner::Ac(s, _) => &s.model().dc,
        }
    }

    fn mode(&self) -> Mode {
        match &self.runner {
            Runner::Dc(..) => Mode::Dc,
            Runner::Ac(..) => Mode::Ac,
        }
    }

    fn scope(&self) -> &'static str {
        if self.list.is_some() {
            "list"
        } else {
            "sweep"
        }
    }

    // Bound the number of possible thermal, voltage and interface records
    // before allocating the Rust report. The byte budget applies separately.
    fn max_length(&self) -> usize {
        let dc = self.model();
        let (mon, extra) = match &self.runner {
            Runner::Dc(_, opts) => (opts.monitored.as_ref(), 0),
            Runner::Ac(_, opts) => (opts.monitored.as_ref(), 2 * dc.n),
        };
        let width = dc.m + extra + mon.map_or(0, |mon| mon.interfaces.len());
        (1_000_000 / width.max(1)).clamp(1, 16_384)
    }

    fn inspect(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Equipment<'a> {
            branch: usize,
            uid: Option<&'a str>,
            source_row: Option<usize>,
            #[serde(flatten)]
            identity: &'a tellegen::contingency::BranchIdentity,
        }
        #[derive(Serialize)]
        struct StatedMismatch {
            bus: usize,
            mismatch_mw: f64,
        }
        #[derive(Serialize)]
        struct StatedCheck {
            ties: usize,
            loop_branches: Vec<usize>,
            star_points: usize,
            worst: Option<StatedMismatch>,
        }
        #[derive(Serialize)]
        struct Inspection<'a> {
            engine_version: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            bring_up: Option<&'a BringUp>,
            #[serde(skip_serializing_if = "Option::is_none")]
            stated_check: Option<StatedCheck>,
            mode: Mode,
            scope: &'static str,
            total: usize,
            excluded: usize,
            max_length: usize,
            base_mva: f64,
            preparation: &'a tellegen::contingency::PrepareReport,
            notes: &'a [Note],
            diagnostics: &'a [powerio::Diagnostic],
            equipment: Vec<Equipment<'a>>,
        }
        let dc = self.model();
        let equipment = (0..dc.m)
            .map(|e| Equipment {
                branch: dc.branch_ids[e],
                uid: dc.branch_uids[e].as_deref(),
                source_row: dc.branch_source_rows[e],
                identity: dc.branch_identity(e),
            })
            .collect();
        encode(&Inspection {
            engine_version: tellegen::VERSION,
            bring_up: match &self.runner {
                Runner::Ac(s, _) => s.bring_up(),
                Runner::Dc(..) => None,
            },
            stated_check: match &self.runner {
                Runner::Dc(s, _) => s.stated_check().map(|check| StatedCheck {
                    ties: check.ties,
                    loop_branches: check.loop_ties.iter().map(|&e| dc.branch_ids[e]).collect(),
                    star_points: check.star_points,
                    worst: check.worst.map(|(k, p)| StatedMismatch {
                        bus: dc.report_bus(k),
                        mismatch_mw: p * dc.base_mva,
                    }),
                }),
                Runner::Ac(..) => None,
            },
            mode: self.mode(),
            scope: self.scope(),
            total: self.total,
            excluded: self.excluded,
            max_length: self.max_length(),
            base_mva: dc.base_mva,
            preparation: &dc.preparation,
            notes: &self.notes,
            diagnostics: dc.diagnostics(),
            equipment,
        })
    }

    fn operating_point(&self) -> Result<Vec<u8>> {
        match &self.runner {
            Runner::Dc(s, opts) => encode(&s.operating_point(opts)?),
            Runner::Ac(s, opts) => encode(&PowerFlowReport::new(
                s.model(),
                s.base(),
                opts.base_rating,
            )?),
        }
    }

    fn continuation(&self, request_json: &str) -> Result<Vec<u8>> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Trace {
            case: usize,
            #[serde(default)]
            options: Fields,
        }

        let request: Trace = read_request(request_json)?;
        let Runner::Ac(study, opts) = &self.runner else {
            return Err(request_error("continuation requires an AC study"));
        };
        let case = self.named_case(request.case)?;
        let cpf: CpfOptions = typed(
            request.options,
            &[
                "first_step",
                "max_step",
                "min_step",
                "step_iterations",
                "max_controlled_steps",
                "arc_step",
                "min_arc_step",
                "max_arc_step",
                "max_arc_steps",
                "past_fold",
                "weakest",
                "ehv_kv",
            ],
        )?;
        // Limit the vectors built before the bounded JSON writer sees them.
        let steps = u64::from(cpf.max_controlled_steps) + u64::from(cpf.max_arc_steps);
        if steps > (output::MAX_BYTES / std::mem::size_of::<CpfPoint>()) as u64 {
            return Err(EngineError::new(
                ErrorCode::OutOfRange,
                "reduce the continuation step budgets to fit the browser result limit",
            ));
        }
        encode(&study.continuation(case, opts, &cpf)?)
    }

    fn named_case(&self, index: usize) -> Result<&tellegen::contingency::ContingencyCase> {
        self.list
            .as_ref()
            .and_then(|list| list.cases().get(index))
            .ok_or_else(|| request_error("expected a resolved named case position"))
    }

    fn detail(&self, target: Target, verify: bool) -> Result<Vec<u8>> {
        let case = match target {
            Target::Case { case } => Some(self.named_case(case)?),
            Target::Branch { branch } => {
                if self.list.is_some() {
                    return Err(request_error(
                        "select a case position from the attached list",
                    ));
                }
                // The general solver can inspect any branch. A browser study
                // restricts details to the same live rows as its outage sweep.
                let dc = self.model();
                let selected = dc
                    .branch_ids
                    .iter()
                    .enumerate()
                    .any(|(e, &id)| id == branch && dc.sw[e] > 0. && self.outages.keeps(dc, e));
                if !selected {
                    return Err(request_error("select a branch from this outage sweep"));
                }
                None
            }
        };
        match (&self.runner, case, target) {
            (Runner::Dc(s, opts), None, Target::Branch { branch }) => {
                let key = BranchKey::Row(branch);
                let mut report = s.outage_detail(&key, opts)?;
                if verify {
                    report.flows = s.outage_brute_force(&key, opts)?;
                    if report.status == OutageStatus::NearSingular {
                        report.status = OutageStatus::Screened;
                    }
                }
                encode(&report)
            }
            (Runner::Dc(s, opts), Some(case), _) => {
                let mut report = s.case_detail(case, opts)?;
                if verify {
                    report.flows = s.case_brute_force(case, opts)?;
                    if report.status == Some(OutageStatus::NearSingular) {
                        report.status = Some(OutageStatus::Screened);
                    }
                }
                encode(&report)
            }
            (Runner::Ac(s, opts), None, Target::Branch { branch }) => {
                let key = BranchKey::Row(branch);
                let report = if verify {
                    s.outage_brute_force(&key, opts)?
                } else {
                    s.outage_detail(&key, opts)?
                };
                encode(&report)
            }
            (Runner::Ac(s, opts), Some(case), _) => {
                let report = if verify {
                    s.case_brute_force(case, opts)?
                } else {
                    s.case_detail(case, opts)?
                };
                encode(&report)
            }
            _ => Err(request_error("expected a branch or case")),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Target {
    Branch { branch: usize },
    Case { case: usize },
}

/// Prepared outage study. Free the handle when the network or options change.
#[wasm_bindgen]
pub struct ContingencyStudy {
    study: Study,
    values: Vec<f64>,
}

#[wasm_bindgen]
impl ContingencyStudy {
    #[wasm_bindgen(constructor)]
    pub fn new(
        module_json: &str,
        request_json: &str,
    ) -> std::result::Result<ContingencyStudy, JsValue> {
        install_panic_hook();
        ensure_input_text(module_json)?;
        ensure_input_text(request_json)?;
        let study = Study::new(module_json, request_json).map_err(engine_err)?;
        Ok(Self {
            study,
            values: Vec::new(),
        })
    }

    pub fn inspect(&self) -> std::result::Result<Vec<u8>, JsValue> {
        self.study.inspect().map_err(engine_err)
    }

    pub fn operating_point(&self) -> std::result::Result<Vec<u8>, JsValue> {
        self.study.operating_point().map_err(engine_err)
    }

    /// Trace a named AC opening without replacing the study's base state.
    pub fn continuation(&self, request_json: &str) -> std::result::Result<Vec<u8>, JsValue> {
        ensure_input_text(request_json)?;
        self.study.continuation(request_json).map_err(engine_err)
    }

    pub fn detail(&self, target_json: &str, verify: bool) -> std::result::Result<Vec<u8>, JsValue> {
        ensure_input_text(target_json)?;
        let target = serde_json::from_str(target_json).map_err(|e| engine_err(request_error(e)))?;
        self.study.detail(target, verify).map_err(engine_err)
    }

    /// UTF-8 JSON. A requested DC matrix transfers separately.
    pub fn screen(
        &mut self,
        start: usize,
        length: usize,
        progress: &js_sys::Function,
    ) -> std::result::Result<Vec<u8>, JsValue> {
        self.values = Vec::new();
        let Packet { json, values } = self
            .study
            .run(start, length, |done, total| {
                progress
                    .call2(
                        &JsValue::UNDEFINED,
                        &JsValue::from_f64(done as f64),
                        &JsValue::from_f64(total as f64),
                    )
                    .is_ok()
            })
            .map_err(engine_err)?;
        self.values = values;
        Ok(json)
    }

    /// Branch-major MW values. A missing observation is NaN.
    pub fn take_flows(&mut self) -> Vec<f64> {
        std::mem::take(&mut self.values)
    }
}

#[cfg(test)]
mod tests;
