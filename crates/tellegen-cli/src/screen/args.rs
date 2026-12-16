use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use tellegen::contingency::{
    ac::{
        AcBase, AcScreenOptions, Adjust, FlowChange, Loading, QLimits, Slack, Start, VoltageBand,
        CLOSURE_MVA,
    },
    engine::{BranchKey, DcSetup, Susceptance},
    report::{IslandPolicy, ScreenOptions, DEFAULT_CHUNK},
    BranchFilter, FlowBase, Hvdc, IslandChoice, KvRange, Losses, MergeRule, Rating,
};

pub(super) const HELP: &str = "\
tellegen screen CASE [OPTIONS]

Screen one outage per branch or a named contingency list. CASE is a balanced
PowerIO input or a .pio.json module. Use - for a stored module on stdin.
The default writes one JSON report to stdout. DC power is in MW. Loading
is a fraction of the selected limit. AC quantities use the units below.

Study files
  --con FILE [--sub FILE]     Named cases and optional subsystems
  --mon FILE [--sub FILE]     Monitored branches and signed interfaces
  --dialect psse|tara         Study syntax (default psse)
  --exc FILE                  TARA exclusions with --mon
  --include NAME=FILE         Supply one named exclusion include, repeatable
  --dispatch FILE             JSON object mapping prepared generator rows
                              (one-based) to active power in MW
  --formulation dc|ac         DC by default

Preparation
  --merge none|exact|psse|psse=X   Zero-impedance rule, X in per unit
  --island reference|largest|whole|BUS   Initial AC island or original bus
  --hvdc inject|ignore         Scheduled transfer treatment
  --dc-base dc|stated-ac       Initial branch flow calculation
  --dc-susceptance nominal|stated   Nominal or stored voltage magnitudes
  --losses none|stated         Active loss allocation

Coverage
  --threshold X                Loading fraction (default 1)
  --rating a|b|c               DC default A, AC contingency default B
  --islands drop|report        Treatment of post-outage splits
  --monitor-kv LOW:HIGH        Inclusive range for both ends in kV
  --monitor-areas A,B          Keep lines touching a listed area
  --contingency-kv LOW:HIGH    Filter single DC outages by kV
  --contingency-areas A,B      Filter single DC outages by area
  --range START:COUNT          Zero-based slice of outages or expanded cases
  --branch ROW | --uid ID      One outage by prepared row (one-based) or UID
  --case-index N               One case in the expanded list (zero-based)
  --brute-force                Independently refactor the requested detail
  --operating-point            Return scheduled generation and base flows

Execution and outputs
  --threads N  --block N  --chunk N  --repeats N
  --chunk defaults to 256 for DC and 16 for AC screening.
  --progress                   Emit progress as JSON lines on stderr
  --flow-table[=on|off]        DC post-outage MW table, on with --mon
  --flow-csv FILE              DC table with blank missing values
  --max-violations N           Keep at most N rows per violation list
  --out FILE                   Write the JSON report to a new file
  --timing-json FILE           Write elapsed times in milliseconds separately
  --emit-matpower FILE         Export the original network through PowerIO
  --help  --version";

pub(super) const AC_HELP: &str = "\
tellegen pf CASE [OPTIONS]
tellegen screen CASE --formulation ac [OPTIONS]

Power flow and AC screen
  --dispatch FILE       JSON object mapping one-based generator rows to MW
  --tolerance X         Positive per-unit mismatch tolerance
  --max-iterations N    Newton iteration budget, zero checks the initial state
  --start auto|case|flat|solved   Initial voltage profile
  --slack single|distributed      Active-power balancing
  --q-limits ignore|immediately|after:X   X in per unit
  --taps MODE  --switched-shunts MODE  --phase-shifters MODE
    Each MODE is case, locked, enabled or continuous.
  --rating a|b|c        Default A for pf, B for AC contingency results
  --merge none|exact|psse|psse=X  --island reference|largest|whole|BUS
  --hvdc inject|ignore  --threads N  --repeats N  --progress
  --out FILE  --timing-json FILE  --emit-matpower FILE

AC screen only
  --ac-base case|stored[:MVA]   Optional stored-state closure tolerance
  --base-rating a|b|c           Default A
  --prefilter X                 DC loading fraction for prescreening
  --voltage emergency|normal|off|LOW:HIGH   Bus limits in per unit
  --line-loading mva|current    --transformer-loading mva|current
  --min-flow-change MVA:FRACTION  Minimum change for an overload
  --min-voltage-change PU       Minimum change for a voltage violation
  --max-voltage-change PU       Maximum allowed voltage change
  --continuation                Trace the named case selected by --case-index

Power flow reports use MW, MVAr, MVA, per-unit voltages and angles in degrees.
A stored module on stdin uses CASE -. A completed solve reports its status
and any unsettled controls. See tellegen screen --help for the study files.";

#[derive(Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Dc,
    Ac,
    Pf,
}

#[derive(Default)]
pub(super) struct Files {
    pub case: PathBuf,
    pub con: Option<PathBuf>,
    pub sub: Option<PathBuf>,
    pub mon: Option<PathBuf>,
    pub tara: bool,
    pub exc: Option<PathBuf>,
    pub includes: BTreeMap<String, PathBuf>,
    pub dispatch: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub csv: Option<PathBuf>,
    pub timing: Option<PathBuf>,
    pub matpower: Option<PathBuf>,
}

#[derive(Default)]
pub(super) enum Selection {
    #[default]
    All,
    Range(usize, usize),
    Branch(BranchKey),
    Case(usize),
    Point,
}

#[derive(Default)]
pub(super) struct Args {
    pub mode: Mode,
    pub ac: AcScreenOptions,
    pub ac_base: AcBase,
    pub continuation: bool,
    pub files: Files,
    pub setup: DcSetup,
    pub options: ScreenOptions,
    pub outages: BranchFilter,
    pub selection: Selection,
    pub brute: bool,
    pub progress: bool,
    pub threads: usize,
    pub chunk: usize,
    pub repeats: usize,
    pub cap: Option<usize>,
}

fn count(flag: &str, s: &str, min: usize, max: usize) -> Result<usize, String> {
    s.parse()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{flag} requires an integer in {min}..={max}"))
}

fn nonnegative(flag: &str, s: &str) -> Result<f64, String> {
    s.parse::<f64>()
        .ok()
        .filter(|x| x.is_finite() && *x >= 0.)
        .ok_or_else(|| format!("{flag} requires a finite nonnegative number"))
}

fn areas(flag: &str, s: &str) -> Result<Vec<usize>, String> {
    s.split(',')
        .map(|area| count(flag, area.trim(), 0, usize::MAX))
        .collect()
}

fn kv(flag: &str, s: &str) -> Result<KvRange, String> {
    let (lo, hi) = s
        .split_once(':')
        .ok_or_else(|| format!("{flag} expects LOW:HIGH"))?;
    let (low, high) = (nonnegative(flag, lo)?, nonnegative(flag, hi)?);
    if low > high {
        return Err(format!("{flag} lower bound exceeds its upper bound"));
    }
    Ok(KvRange { low, high })
}

pub(super) fn parse(raw: &[String], power_flow: bool) -> Result<Args, String> {
    let mut args = Args {
        mode: if power_flow { Mode::Pf } else { Mode::Dc },
        threads: std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(256),
        chunk: DEFAULT_CHUNK,
        repeats: 1,
        ..Default::default()
    };
    let mut used = HashSet::new();
    let mut positional = false;
    let mut it = raw.iter().map(String::as_str).peekable();
    let files = &mut args.files;
    let opts = &mut args.options;
    let setup = &mut args.setup;
    while let Some(word) = it.next() {
        if !word.starts_with("--") {
            if positional || word.is_empty() || (word.starts_with('-') && word != "-") {
                return Err(format!("unexpected argument {word}"));
            }
            files.case = word.into();
            positional = true;
            continue;
        }
        let (flag, inline) = word
            .split_once('=')
            .map_or((word, None), |(k, v)| (k, Some(v)));
        if !used.insert(flag) && flag != "--include" {
            return Err(format!("repeated option {flag}"));
        }
        let mut value = || {
            inline
                .or_else(|| it.next())
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        let invalid = || format!("invalid value for {flag}");
        match flag {
            "--con" => files.con = Some(value()?.into()),
            "--sub" => files.sub = Some(value()?.into()),
            "--mon" => files.mon = Some(value()?.into()),
            "--exc" => files.exc = Some(value()?.into()),
            "--dispatch" => files.dispatch = Some(value()?.into()),
            "--out" => files.output = Some(value()?.into()),
            "--timing-json" => files.timing = Some(value()?.into()),
            "--emit-matpower" => files.matpower = Some(value()?.into()),
            "--flow-csv" => files.csv = Some(value()?.into()),
            "--include" => {
                let (k, v) = value()?.split_once('=').ok_or_else(invalid)?;
                if k.is_empty()
                    || v.is_empty()
                    || files.includes.insert(k.into(), v.into()).is_some()
                {
                    return Err("each --include needs a unique NAME=FILE".into());
                }
            }
            "--dialect" => {
                files.tara = match value()? {
                    "psse" => false,
                    "tara" => true,
                    _ => return Err(invalid()),
                }
            }
            "--formulation" if !power_flow => {
                args.mode = match value()? {
                    "dc" => Mode::Dc,
                    "ac" => Mode::Ac,
                    _ => return Err(invalid()),
                }
            }
            "--tolerance" => args.ac.pf.tolerance = nonnegative(flag, value()?)?,
            "--max-iterations" => {
                args.ac.pf.max_iterations = value()?.parse().map_err(|_| invalid())?
            }
            "--start" => {
                args.ac.pf.start = match value()? {
                    "auto" => Start::Auto,
                    "case" => Start::Case,
                    "flat" => Start::Flat,
                    "solved" => Start::Solved,
                    _ => return Err(invalid()),
                }
            }
            "--slack" => {
                args.ac.pf.slack = match value()? {
                    "single" => Slack::Single,
                    "distributed" => Slack::Distributed,
                    _ => return Err(invalid()),
                }
            }
            "--q-limits" => {
                args.ac.pf.q_limits = match value()? {
                    "ignore" => QLimits::Ignore,
                    "immediately" => QLimits::Immediately,
                    x if x.starts_with("after:") => {
                        QLimits::AfterMismatch(nonnegative(flag, &x[6..])?)
                    }
                    _ => return Err(invalid()),
                }
            }
            "--taps" | "--phase-shifters" | "--switched-shunts" => {
                let mode = match value()? {
                    "case" => Adjust::Case,
                    "locked" => Adjust::Locked,
                    "enabled" => Adjust::Enabled,
                    "continuous" => Adjust::Continuous,
                    _ => return Err(invalid()),
                };
                match flag {
                    "--taps" => args.ac.pf.controls.taps = mode,
                    "--phase-shifters" => args.ac.pf.controls.phase_shifters = mode,
                    _ => args.ac.pf.controls.switched_shunts = mode,
                }
            }
            "--ac-base" => {
                args.ac_base = match value()? {
                    "case" => AcBase::Case,
                    "stored" => AcBase::Stored {
                        min_mva: CLOSURE_MVA,
                    },
                    v if v.starts_with("stored:") => AcBase::Stored {
                        min_mva: nonnegative(flag, &v[7..])?,
                    },
                    _ => return Err(invalid()),
                }
            }
            "--voltage" => {
                args.ac.voltage = match value()? {
                    "off" => VoltageBand::Off,
                    "normal" => VoltageBand::Normal,
                    "emergency" => VoltageBand::Emergency,
                    v => {
                        let KvRange { low, high } = kv(flag, v)?;
                        VoltageBand::Fixed { low, high }
                    }
                }
            }
            "--base-rating" => {
                args.ac.base_rating = match value()?.to_ascii_lowercase().as_str() {
                    "a" => Rating::A,
                    "b" => Rating::B,
                    "c" => Rating::C,
                    _ => return Err(invalid()),
                }
            }
            "--prefilter" => args.ac.prefilter = Some(nonnegative(flag, value()?)?),
            "--line-loading" | "--transformer-loading" => {
                let mode = match value()? {
                    "mva" => Loading::Power,
                    "current" => Loading::Current,
                    _ => return Err(invalid()),
                };
                if flag == "--line-loading" {
                    args.ac.line_loading = mode;
                } else {
                    args.ac.transformer_loading = mode;
                }
            }
            "--max-voltage-change" => {
                args.ac.max_voltage_change = Some(nonnegative(flag, value()?)?)
            }
            "--min-voltage-change" => {
                args.ac.min_voltage_change = Some(nonnegative(flag, value()?)?)
            }
            "--min-flow-change" => {
                let (mw, f) = value()?.split_once(':').ok_or_else(invalid)?;
                args.ac.min_flow_change = Some(FlowChange {
                    mva: nonnegative(flag, mw)?,
                    of_rating: nonnegative(flag, f)?,
                });
            }
            "--continuation" if inline.is_none() => args.continuation = true,
            "--threshold" => opts.threshold = nonnegative(flag, value()?)?,
            "--threads" => args.threads = count(flag, value()?, 1, 256)?,
            "--block" => opts.block = count(flag, value()?, 1, 4096)?,
            "--chunk" => args.chunk = count(flag, value()?, 1, 65536)?,
            "--repeats" => args.repeats = count(flag, value()?, 1, 10000)?,
            "--max-violations" => args.cap = Some(count(flag, value()?, 0, usize::MAX)?),
            "--progress" if inline.is_none() => args.progress = true,
            "--brute-force" if inline.is_none() => args.brute = true,
            "--operating-point" if inline.is_none() => args.selection = Selection::Point,
            "--branch" => {
                args.selection =
                    Selection::Branch(BranchKey::Row(count(flag, value()?, 1, usize::MAX)?))
            }
            "--uid" => args.selection = Selection::Branch(BranchKey::Uid(value()?.into())),
            "--case-index" => {
                args.selection = Selection::Case(count(flag, value()?, 0, usize::MAX)?)
            }
            "--range" => {
                let (s, n) = value()?.split_once(':').ok_or_else(invalid)?;
                args.selection = Selection::Range(
                    count(flag, s, 0, usize::MAX)?,
                    count(flag, n, 1, usize::MAX)?,
                );
            }
            "--monitor-kv" => opts.monitor.kv = Some(kv(flag, value()?)?),
            "--monitor-areas" => opts.monitor.areas = Some(areas(flag, value()?)?),
            "--contingency-kv" => args.outages.kv = Some(kv(flag, value()?)?),
            "--contingency-areas" => args.outages.areas = Some(areas(flag, value()?)?),
            "--rating" => {
                opts.rating = match value()?.to_ascii_lowercase().as_str() {
                    "a" => Rating::A,
                    "b" => Rating::B,
                    "c" => Rating::C,
                    _ => return Err(invalid()),
                }
            }
            "--islands" => {
                opts.islands = match value()? {
                    "drop" => IslandPolicy::Drop,
                    "report" => IslandPolicy::Report,
                    _ => return Err(invalid()),
                }
            }
            "--merge" => {
                setup.prepare.merge = match value()? {
                    "none" => MergeRule::None,
                    "exact" => MergeRule::Exact,
                    "psse" => MergeRule::Psse,
                    s if s.starts_with("psse=") => MergeRule::PsseThreshold {
                        threshold: nonnegative(flag, &s[5..])?,
                    },
                    _ => return Err(invalid()),
                }
            }
            "--island" => {
                setup.prepare.island = match value()? {
                    "largest" => IslandChoice::Largest,
                    "whole" => IslandChoice::Whole,
                    "reference" => IslandChoice::Reference,
                    s => IslandChoice::Containing {
                        bus: count(flag, s, 1, usize::MAX)?,
                    },
                }
            }
            "--hvdc" => {
                setup.prepare.hvdc = match value()? {
                    "inject" => Hvdc::Inject,
                    "ignore" => Hvdc::Ignore,
                    _ => return Err(invalid()),
                }
            }
            "--dc-base" => {
                setup.base.flows = match value()? {
                    "dc" => FlowBase::Dc,
                    "stated-ac" | "stated_ac" => FlowBase::StatedAc,
                    _ => return Err(invalid()),
                }
            }
            "--dc-susceptance" => {
                setup.susceptance = match value()? {
                    "nominal" => Susceptance::Nominal,
                    "stated" => Susceptance::Stated,
                    _ => return Err(invalid()),
                }
            }
            "--losses" => {
                setup.base.losses = match value()? {
                    "none" => Losses::None,
                    "stated" => Losses::Stated,
                    _ => return Err(invalid()),
                }
            }
            "--flow-table" => {
                let switch = inline.or_else(|| it.next_if(|v| matches!(*v, "on" | "off")));
                opts.flow_table = Some(match switch {
                    None | Some("on") => true,
                    Some("off") => false,
                    _ => return Err(invalid()),
                })
            }
            _ => return Err(format!("unknown option or unexpected value {word}")),
        }
    }
    if !positional {
        return Err("screen requires a case path or - for a stored module".into());
    }
    if [
        "--range",
        "--branch",
        "--uid",
        "--case-index",
        "--operating-point",
    ]
    .iter()
    .filter(|&&k| used.contains(k))
    .count()
        > 1
    {
        return Err("select only one range, branch, case or operating point".into());
    }
    if files.sub.is_some() && files.con.is_none() && files.mon.is_none() {
        return Err("--sub requires --con or --mon".into());
    }
    if files.exc.is_some() && (!files.tara || files.mon.is_none()) {
        return Err("--exc requires --dialect tara and --mon".into());
    }
    if !files.includes.is_empty() && files.exc.is_none() {
        return Err("--include requires --exc".into());
    }
    if files.con.is_some()
        && (!args.outages.is_empty()
            || !matches!(
                args.selection,
                Selection::All | Selection::Range(..) | Selection::Case(_)
            ))
    {
        return Err("--con accepts named cases, --range or --case-index".into());
    }
    if matches!(args.selection, Selection::Case(_)) && files.con.is_none() {
        return Err("--case-index requires --con".into());
    }
    if args.brute && !matches!(args.selection, Selection::Branch(_) | Selection::Case(_)) {
        return Err("--brute-force requires --branch, --uid or --case-index".into());
    }
    if files.csv.is_some() {
        if opts.flow_table == Some(false) {
            return Err("--flow-csv requires the flow table".into());
        }
        opts.flow_table = Some(true);
    }
    if !matches!(args.selection, Selection::All | Selection::Range(..))
        && (opts.flow_table.is_some() || args.cap.is_some() || !args.outages.is_empty())
    {
        return Err(
            "outage filters, table output and violation caps require a batch or range".into(),
        );
    }
    let refuse = |flags: &[&str], scope: &str| -> Result<(), String> {
        if let Some(flag) = flags.iter().find(|&&f| used.contains(f)) {
            return Err(format!("{flag} applies to {scope}"));
        }
        Ok(())
    };
    if args.mode != Mode::Dc {
        refuse(
            &[
                "--block",
                "--flow-table",
                "--flow-csv",
                "--contingency-kv",
                "--contingency-areas",
                "--dc-base",
                "--dc-susceptance",
                "--losses",
            ],
            "a DC screen",
        )?;
        args.ac.pf.validate().map_err(|e| e.to_string())?;
        args.ac.monitor = opts.monitor.clone();
        args.ac.islands = opts.islands;
        args.ac.threshold = opts.threshold;
        if used.contains("--rating") {
            args.ac.rating = opts.rating;
        }
    } else {
        if args.ac.pf.slack == Slack::Distributed {
            return Err("--slack distributed requires AC power flow or screening".into());
        }
        refuse(
            &[
                "--tolerance",
                "--max-iterations",
                "--start",
                "--q-limits",
                "--taps",
                "--switched-shunts",
                "--phase-shifters",
            ],
            "AC power flow and AC screening",
        )?;
    }
    if args.mode != Mode::Ac {
        refuse(
            &[
                "--ac-base",
                "--base-rating",
                "--prefilter",
                "--voltage",
                "--line-loading",
                "--transformer-loading",
                "--min-flow-change",
                "--min-voltage-change",
                "--max-voltage-change",
                "--continuation",
            ],
            "an AC screen",
        )?;
    }
    if power_flow {
        refuse(
            &[
                "--con",
                "--sub",
                "--mon",
                "--dialect",
                "--threshold",
                "--islands",
                "--range",
                "--chunk",
                "--branch",
                "--uid",
                "--case-index",
                "--brute-force",
                "--operating-point",
                "--max-violations",
                "--monitor-kv",
                "--monitor-areas",
            ],
            "contingency screening",
        )?;
    }
    if files.mon.is_some() {
        refuse(
            &["--voltage", "--max-voltage-change"],
            "AC screening without --mon, which defines its own voltage limits",
        )?;
    }
    if matches!(args.selection, Selection::Point) {
        refuse(&["--threshold", "--islands"], "post-outage results")?;
        if args.mode == Mode::Ac {
            refuse(
                &[
                    "--mon",
                    "--monitor-areas",
                    "--monitor-kv",
                    "--voltage",
                    "--line-loading",
                    "--transformer-loading",
                    "--min-flow-change",
                    "--min-voltage-change",
                    "--max-voltage-change",
                    "--rating",
                ],
                "post-outage AC results. Use --base-rating for the operating point",
            )?;
        }
    }
    if args.continuation && (!matches!(args.selection, Selection::Case(_)) || args.brute) {
        return Err("--continuation requires --case-index and excludes --brute-force".into());
    }
    if args.ac.prefilter.is_some()
        && !matches!(args.selection, Selection::All | Selection::Range(..))
    {
        return Err("--prefilter requires a batch or range".into());
    }
    // AC work includes a fresh nonlinear solve per case. Smaller chunks
    // let the pool share short studies and report progress more often.
    if args.mode == Mode::Ac && !used.contains("--chunk") {
        args.chunk = 16;
    }
    Ok(args)
}
