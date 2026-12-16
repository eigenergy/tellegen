//! Build the large, regular bus and branch tables directly. Keep the JSON
//! protocol for the remaining metadata, diagnostics and stop reports.
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use tellegen::{
    BranchConstraintResult, BranchFlow, BranchLoading, BranchScalar, BusInjection, BusScalar,
    GenDispatch, LoadingBasis, LoadingEnd, RatingSource, SolveOutcome,
};

// serde_json maps a non-finite number to null. An absent optional field
// stays absent even though a present, non-finite value becomes Python None.
fn number(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

fn rows<T>(
    tables: &Bound<'_, PyDict>,
    name: &str,
    column: &mut Option<Vec<T>>,
    write: impl Fn(&Bound<'_, PyDict>, T) -> PyResult<()>,
) -> PyResult<()> {
    let Some(values) = column else { return Ok(()) };
    let py = tables.py();
    let list = PyList::empty(py);
    // Leave [] in the serialized metadata so dict.update keeps the field's
    // position. A missing column never gets a placeholder.
    for value in values.drain(..) {
        let item = PyDict::new(py);
        write(&item, value)?;
        list.append(item)?;
    }
    tables.set_item(name, list)
}

fn bus(row: &Bound<'_, PyDict>, bus: usize, uid: Option<String>) -> PyResult<()> {
    let py = row.py();
    row.set_item(pyo3::intern!(py, "bus"), bus)?;
    if let Some(uid) = uid {
        row.set_item(pyo3::intern!(py, "uid"), uid)?;
    }
    Ok(())
}

fn scalar(row: &Bound<'_, PyDict>, value: BusScalar) -> PyResult<()> {
    let BusScalar {
        bus: id,
        uid,
        value,
    } = value;
    bus(row, id, uid)?;
    row.set_item(pyo3::intern!(row.py(), "value"), number(value))
}

fn injection(row: &Bound<'_, PyDict>, value: BusInjection) -> PyResult<()> {
    let BusInjection { bus: id, uid, p, q } = value;
    bus(row, id, uid)?;
    row.set_item(pyo3::intern!(row.py(), "p"), number(p))?;
    row.set_item(pyo3::intern!(row.py(), "q"), number(q))
}

fn product(row: &Bound<'_, PyDict>, value: BranchScalar) -> PyResult<()> {
    let BranchScalar { branch, value } = value;
    row.set_item(pyo3::intern!(row.py(), "branch"), branch)?;
    row.set_item(pyo3::intern!(row.py(), "value"), number(value))
}

fn dispatch(row: &Bound<'_, PyDict>, value: GenDispatch) -> PyResult<()> {
    let GenDispatch { gen, bus, pg, qg } = value;
    row.set_item(pyo3::intern!(row.py(), "gen"), gen)?;
    if let Some(bus) = bus {
        row.set_item(pyo3::intern!(row.py(), "bus"), bus)?;
    }
    row.set_item(pyo3::intern!(row.py(), "pg"), number(pg))?;
    if let Some(qg) = qg {
        row.set_item(pyo3::intern!(row.py(), "qg"), number(qg))?;
    }
    Ok(())
}

fn constraint(row: &Bound<'_, PyDict>, value: BranchConstraintResult) -> PyResult<()> {
    let BranchConstraintResult {
        branch,
        enforced,
        binding,
        relief_per_mw,
    } = value;
    row.set_item(pyo3::intern!(row.py(), "branch"), branch)?;
    row.set_item(pyo3::intern!(row.py(), "enforced"), enforced)?;
    row.set_item(pyo3::intern!(row.py(), "binding"), binding)?;
    if let Some(relief) = relief_per_mw {
        row.set_item(pyo3::intern!(row.py(), "relief_per_mw"), number(relief))?;
    }
    Ok(())
}

fn flow(row: &Bound<'_, PyDict>, value: BranchFlow) -> PyResult<()> {
    let py = row.py();
    let BranchFlow {
        branch,
        uid,
        pf,
        loading,
        loading_info,
        qf,
        pt,
        qt,
    } = value;
    row.set_item(pyo3::intern!(py, "branch"), branch)?;
    if let Some(uid) = uid {
        row.set_item(pyo3::intern!(py, "uid"), uid)?;
    }
    row.set_item(pyo3::intern!(py, "pf"), number(pf))?;
    row.set_item(pyo3::intern!(py, "loading"), number(loading))?;
    if let Some(BranchLoading {
        basis,
        rating,
        rating_source,
        limiting_end,
    }) = loading_info
    {
        let info = PyDict::new(py);
        info.set_item(
            pyo3::intern!(py, "basis"),
            match basis {
                LoadingBasis::Mw => "mw",
                LoadingBasis::Mva => "mva",
            },
        )?;
        if let Some(rating) = rating {
            info.set_item(pyo3::intern!(py, "rating"), number(rating))?;
        }
        if let Some(source) = rating_source {
            info.set_item(
                pyo3::intern!(py, "rating_source"),
                match source {
                    RatingSource::Stated => "stated",
                    RatingSource::Synthesized => "synthesized",
                },
            )?;
        }
        if let Some(end) = limiting_end {
            info.set_item(
                pyo3::intern!(py, "limiting_end"),
                match end {
                    LoadingEnd::From => "from",
                    LoadingEnd::To => "to",
                    LoadingEnd::Both => "both",
                },
            )?;
        }
        row.set_item(pyo3::intern!(py, "loading_info"), info)?;
    }
    if let Some(qf) = qf {
        row.set_item(pyo3::intern!(py, "qf"), number(qf))?;
    }
    if let Some(pt) = pt {
        row.set_item(pyo3::intern!(py, "pt"), number(pt))?;
    }
    if let Some(qt) = qt {
        row.set_item(pyo3::intern!(py, "qt"), number(qt))?;
    }
    Ok(())
}

pub(super) fn as_dict(py: Python<'_>, mut outcome: SolveOutcome) -> PyResult<Py<PyDict>> {
    let tables = PyDict::new(py);
    if let SolveOutcome::Solved(ref mut output) = outcome {
        let response = &mut output.response;
        rows(&tables, "lmp", &mut response.lmp, scalar)?;
        rows(&tables, "lmp_q", &mut response.lmp_q, scalar)?;
        rows(&tables, "vm", &mut response.vm, scalar)?;
        rows(&tables, "va", &mut response.va, scalar)?;
        rows(&tables, "w", &mut response.w, scalar)?;
        rows(&tables, "wr", &mut response.wr, product)?;
        rows(&tables, "wi", &mut response.wi, product)?;
        rows(&tables, "injections", &mut response.injections, injection)?;
        rows(&tables, "flows", &mut response.flows, flow)?;
        rows(&tables, "dispatch", &mut response.dispatch, dispatch)?;
        rows(
            &tables,
            "branch_constraints",
            &mut response.branch_constraints,
            constraint,
        )?;
    }
    let text = py
        .detach(move || serde_json::to_string(&outcome))
        .map_err(|error| super::engine_error(py, error.to_string()))?;
    let result = py
        .import("json")?
        .call_method1("loads", (text,))?
        .cast_into::<PyDict>()?;
    result.update(tables.as_mapping())?;
    Ok(result.unbind())
}
