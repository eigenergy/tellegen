use super::*;
use powerio::LoadVoltageModel;
use powerio::{Branch, Bus, BusId, Generator, Hvdc, Load, Shunt};
use powerio_prob::DcPfInstance;
use powerio_tx::HvdcTreatment;

fn grid() -> BalancedNetwork {
    let nodes = [(91, BusType::Ref), (13, BusType::Pv), (58, BusType::Pq)]
        .map(|(id, kind)| Bus::new(BusId(id), kind, 115.));
    let lines = [(91, 13), (13, 58)].map(|(i, j)| Branch::new(BusId(i), BusId(j), 0.01, 0.1));
    let mut net = BalancedNetwork::in_memory("line", 50., nodes.to_vec(), lines.to_vec());
    for id in [91, 13] {
        let mut machine = Generator::new(BusId(id));
        machine.pmax = 125.;
        machine.pg = 25.;
        machine.qmin = -15.;
        machine.qmax = 20.;
        if id == 13 {
            machine.regulated_bus = Some(BusId(58));
            machine.vg = 1.036;
        }
        net.generators_mut().push(machine);
    }
    net
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-11, "{a} differs from {b}");
}

#[test]
fn zip_shunt_and_remote_voltage_are_on_the_same_rows_and_base() {
    let mut net = grid();
    let mut load = Load::new(BusId(58), 50., 15.);
    load.voltage_model = Some(LoadVoltageModel::Zip {
        p_constant_power: 5.,
        q_constant_power: 3.,
        p_constant_current: 15.,
        q_constant_current: 10.,
        p_constant_impedance: 30.,
        q_constant_impedance: 2.,
        v_nom: None,
        load_type: None,
        scaling: None,
    });
    net.loads_mut().push(load);
    net.shunts_mut().push(Shunt::new(BusId(58), 0.25, 2.));
    for network in [&net, &net.to_normalized().unwrap()] {
        let model = AcModel::from_network(network).unwrap();
        let buses = &model.buses;
        assert_eq!(buses.role[1], BusRole::Pv { bus: 2, vs: 1.036 });
        let v = 0.93;
        let value = |[p, i, z]: [f64; 3]| p + i * v + z * v * v;
        near(value(buses.p_load[2]), (5. + 15. * v + 30. * v * v) / 50.);
        near(value(buses.q_load[2]), (3. + 10. * v + 2. * v * v) / 50.);
        near(buses.gs[2], 0.005);
        near(buses.bs[2], 0.04);
        near(model.gens.qmin[1], -0.3);
        near(model.gens.qmax[1], 0.4);
    }
}

#[test]
fn the_instance_hvdc_policy_controls_both_powers_even_without_active_transfer() {
    let mut net = grid();
    let mut line = Hvdc::new(BusId(13), BusId(58));
    line.qf = 8.;
    line.qt = -11.;
    net.hvdc_mut().push(line);
    for (pf, pt) in [(0., 0.), (15., 14.)] {
        let h = &mut net.hvdc_mut()[0];
        h.pf = pf;
        h.pt = pt;
        h.loss0 = pf - pt;
        h.pmax = 25.;
        for (mode, scale) in [
            (HvdcTreatment::Ignore, 0.),
            (HvdcTreatment::FixedInjection, 1.),
        ] {
            for network in [net.clone(), net.to_normalized().unwrap()] {
                let case = DcPfInstance::from_network_with_hvdc(network, mode).unwrap();
                let dc = DcModel::from_instance(&case).unwrap();
                let model = AcModel::from_dc(dc.n_source_buses, dc).unwrap();
                near(model.buses.p_load[1][0], pf / 50. * scale);
                near(model.buses.p_load[2][0], -pt / 50. * scale);
                near(model.buses.q_load[1][0], -0.16 * scale);
                near(model.buses.q_load[2][0], 0.22 * scale);
            }
        }
    }
}

#[test]
fn offline_machines_do_not_control_the_voltage_or_move_the_online_entries() {
    let mut net = grid();
    let mut offline = Generator::new(BusId(13));
    offline.in_service = false;
    offline.vg = 0.82;
    net.generators_mut().insert(0, offline);
    let model = AcModel::from_network(&net).unwrap();
    assert_eq!(model.gens.online, 2);
    assert_eq!(model.gens.at_row(0), Some(2));
    assert_eq!(model.gens.rows[..2], [1, 2]);
    assert_eq!(model.buses.role[1], BusRole::Pv { bus: 2, vs: 1.036 });
}

#[test]
fn a_tie_outage_changes_only_the_joined_group() {
    let from = [0, 2, 3, 4];
    let to = [1, 3, 4, 2];
    let z = ZeroZ::build(5, &from, &to, &[true, true, true, false]);
    assert_eq!(z.buses(1), &[0, 1]);
    assert_eq!(z.buses(3), &[2, 3, 4]);
    let labels = z.labels_with(&from, &to, &[true, true, false, true]);
    assert_ne!(labels[3], labels[4]);
    assert_eq!(labels[0], labels[1]);
    assert_eq!(labels[2], labels[3]);
}
