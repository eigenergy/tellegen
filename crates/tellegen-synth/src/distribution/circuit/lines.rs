//! Physical conductor primitives in SI. Keep neutral rows and columns.
use std::f64::consts::TAU;

use powerio::dist::{
    dense::{invert_dense_matrix, DensePivot},
    overhead::{
        calc_carson_impedance, calc_earth_return_log_depth, calc_potential_coefficient,
        CarsonEarth, EarthDepthForm,
    },
    DistLine, DistLineCode, MulticonductorNetwork,
};
use serde_json::{json, Value};

use super::{extras, terminals, ABCN, HEADROOM, HZ, SERVICE_V, SPLIT};
use crate::SynthError;

const INCH: f64 = 0.0254;
const FT: f64 = 0.3048;
const RHO: f64 = 100.;

// PowerIO's IEEE13_Assets example (line_impedance_from_conductors.rs).
// ACSR AC resistance at 60 Hz uses that example's 1.02 × DC assumption.
#[derive(Clone, Copy)]
struct Wire {
    amps: f64,
    r: f64,
    gmr: f64,
    radius: f64,
}

const MAIN: Wire = Wire {
    amps: 730.,
    r: 1.02 * 0.035227273 / 304.8,
    gmr: 0.37320 * INCH,
    radius: 0.927 * INCH / 2.,
};
const SMALL: Wire = Wire {
    amps: 340.,
    r: 1.02 * 0.112121212 / 304.8,
    gmr: 0.09768 * INCH,
    radius: 0.563 * INCH / 2.,
};
const COPPER: Wire = Wire {
    amps: 100.,
    r: 0.607 / 1609.344,
    gmr: 0.13356 * INCH,
    radius: 0.368 * INCH / 2.,
};

#[derive(Clone, Copy)]
pub(super) enum Cable {
    Trunk,
    Lateral(usize),
    Triplex,
    FourWire,
}

impl Cable {
    pub fn map(self) -> Vec<String> {
        match self {
            Self::Trunk | Self::FourWire => terminals(ABCN),
            Self::Lateral(p) => terminals(&[ABCN[p], "4"]),
            Self::Triplex => terminals(SPLIT),
        }
    }

    fn data(self) -> (&'static str, Wire, Wire) {
        match self {
            Self::Trunk => ("acsr556_4_0", MAIN, SMALL),
            Self::Lateral(_) => ("acsr4_0", SMALL, SMALL),
            Self::Triplex => ("triplex_cu1_0", COPPER, COPPER),
            Self::FourWire => ("bundle4_0", SMALL, SMALL),
        }
    }

    fn geometry(self) -> Vec<(f64, f64)> {
        match self {
            Self::Trunk => vec![
                (-4. * FT, 28. * FT),
                (-FT, 28. * FT),
                (3. * FT, 28. * FT),
                (0., 24. * FT),
            ],
            Self::Lateral(_) => vec![(0., 28. * FT), (0., 24. * FT)],
            // PowerIO glm_triplex_lines.rs, 0.08 inch insulation, bare neutral.
            Self::Triplex => {
                let x = COPPER.radius + 0.08 * INCH;
                let h = ((x + COPPER.radius).powi(2) - x * x).sqrt();
                vec![(-x, h), (x, h), (0., 0.)]
            }
            Self::FourWire => vec![(0., 0.), (0., 0.03), (0.03, 0.03), (0.03, 0.)],
        }
    }

    fn code(self, name: &str, runs: f64) -> Result<DistLineCode, SynthError> {
        let (_, hot, neutral) = self.data();
        let xy = self.geometry();
        let n = xy.len();
        let omega = TAU * HZ;
        let mu = 12.566_37e-7;
        let earth = CarsonEarth::new(
            omega * mu / 8.,
            HZ * mu,
            calc_earth_return_log_depth(RHO, HZ, EarthDepthForm::OpenDss),
        );
        let zero = vec![vec![0.; n]; n];
        let mut potential = zero.clone();
        let mut code = DistLineCode::new(name, zero.clone(), zero);
        let mut limits = vec![hot.amps * runs; n];
        limits[n - 1] = neutral.amps * runs;
        code.i_max = Some(limits);
        let overhead = matches!(self, Self::Trunk | Self::Lateral(_));
        for (i, &(x, h)) in xy.iter().enumerate() {
            let w = if i + 1 == n { neutral } else { hot };
            for (j, &(u, k)) in xy.iter().enumerate() {
                let d = (x - u).hypot(h - k);
                let z = calc_carson_impedance(if i == j { w.gmr } else { d }, earth);
                code.r_series[i][j] = (z.re + if i == j { w.r } else { 0. }) / runs;
                code.x_series[i][j] = z.im / runs;
                if overhead {
                    potential[i][j] = calc_potential_coefficient(
                        (x - u).hypot(h + k),
                        if i == j { w.radius } else { d },
                    );
                }
            }
        }
        if overhead {
            let inverse = invert_dense_matrix(&potential, DensePivot::Partial, 0., 0.)
                .ok_or_else(|| SynthError::Build("invalid overhead wire spacing".into()))?;
            for (i, row) in code.b_from.iter_mut().enumerate() {
                for (j, b) in row.iter_mut().enumerate() {
                    *b = inverse[i.max(j)][i.min(j)] * TAU * 8.854e-12 * omega * runs / 2.;
                }
            }
            code.b_to.clone_from(&code.b_from);
        }
        code.extras = extras(json!({
            "rule":"simplified_carson", "runs":runs, "earth_ohm_m":RHO,
            "xy_m":xy, "charging":overhead, "hot_neutral_gmr_m":[hot.gmr, neutral.gmr],
            "hot_neutral_r_ohm_m":[hot.r, neutral.r], "hot_neutral_radius_m":[hot.radius, neutral.radius]
        }));
        Ok(code)
    }

    pub fn connect(
        self,
        net: &mut MulticonductorNetwork,
        (from, to): (&str, &str),
        upgrades: &super::Upgrades,
        metres: f64,
        amps: f64,
        mut record: Value,
    ) -> Result<(), SynthError> {
        let (family, wire, _) = self.data();
        // A short connection still needs conductor at both terminations.
        let length = metres.max(1.);
        let drop_screen = |v| amps * wire.r * length / (0.02 * v);
        let min_runs = match self {
            Self::Triplex => drop_screen(120.),
            Self::FourWire => drop_screen(super::calc_wye_phase_voltage(SERVICE_V)),
            _ => 1.,
        };
        // Screen secondary runs for 2% resistive drop as well as ampacity.
        let runs = (HEADROOM * amps / wire.amps).max(min_runs).ceil().max(1.);
        let doublings = upgrades.lines.get(to).copied().unwrap_or(0);
        let runs = runs * f64::from(1u32 << doublings);
        record["parallel_doublings"] = json!(doublings);
        record["runs"] = json!(runs);
        // Six runs cover even a 30 kW split service at the 250 m limit.
        if runs > 6. {
            record["warning"] = json!(format!(
                "{runs} parallel runs represent an electrical equivalent. Review the supply layout."
            ));
        }
        let name = format!("{family}_x{runs}");
        if net.linecode(&name).is_none() {
            net.line_codes_mut().push(self.code(&name, runs)?);
        }
        let mut line = DistLine::new(
            format!("line_{to}"),
            from,
            to,
            self.map(),
            self.map(),
            &name,
            length,
        );
        line.i_max = net.linecode(&name).and_then(|c| c.i_max.clone());
        record["route_m"] = json!(metres);
        record["peak_a"] = json!(amps);
        line.extras = extras(record);
        net.lines_mut().push(line);
        Ok(())
    }
}
