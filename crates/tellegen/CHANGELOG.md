# Changelog

Written by release-plz from the commits between tags. Releases through 0.1.1,
when all three surfaces moved together, are in the
[root `CHANGELOG.md`](../../CHANGELOG.md).

## [0.10.2](https://github.com/eigenergy/tellegen/compare/v0.10.1...v0.10.2) - 2027-01-01

### Changed

- Update PowerIO from 0.12.9 to 0.12.10 ([#795](https://github.com/eigenergy/tellegen/pull/795))

## [0.10.1](https://github.com/eigenergy/tellegen/compare/v0.10.0...v0.10.1) - 2026-12-30

### Added

- Enforce a bus's voltage unbalance cap in multiconductor AC OPF ([#716](https://github.com/eigenergy/tellegen/pull/716))

## [0.10.0](https://github.com/eigenergy/tellegen/compare/v0.9.1...v0.10.0) - 2026-12-30

### Breaking

- Accept multiconductor OPF points independently of the working bases ([#710](https://github.com/eigenergy/tellegen/pull/710))
- Choose the solver's coordinates for multiconductor AC OPF ([#712](https://github.com/eigenergy/tellegen/pull/712))

### Added

- Choose how many threads the AC OPF linear solver uses ([#723](https://github.com/eigenergy/tellegen/pull/723))
- Add retained BalancedInput handle for large transmission cases ([#749](https://github.com/eigenergy/tellegen/pull/749))
- Compute galvanic zones and their voltage and power bases for multiconductor networks ([#711](https://github.com/eigenergy/tellegen/pull/711))
- Offer the multiconductor OPF solver coordinates in the engine and the settings panel ([#713](https://github.com/eigenergy/tellegen/pull/713))
- Let multiconductor AC OPF switch off the linear solver's inner refinement ([#714](https://github.com/eigenergy/tellegen/pull/714))

### Changed

- Update PowerIO from 0.12.8 to 0.12.9 ([#755](https://github.com/eigenergy/tellegen/pull/755))
- Update POUNCE from 0.21.0 to 0.24.0 ([#722](https://github.com/eigenergy/tellegen/pull/722))
- Check DC contingency screens against fresh power flows ([#731](https://github.com/eigenergy/tellegen/pull/731))
- Update POUNCE from 0.24.0 to 0.24.1 for AC optimal power flow and transmission switching ([#765](https://github.com/eigenergy/tellegen/pull/765))

### Fixed

- Keep sensitivity helpers out of the mc-opf-only build ([#750](https://github.com/eigenergy/tellegen/pull/750))

## [0.9.1](https://github.com/eigenergy/tellegen/compare/v0.9.0...v0.9.1) - 2026-12-23

### Changed

- Separate finite winding ratings from ideal star-leg rejection ([#733](https://github.com/eigenergy/tellegen/pull/733))
- Update PowerIO from 0.12.7 to 0.12.8 ([#741](https://github.com/eigenergy/tellegen/pull/741))

### Fixed

- Require a reference bus in every energized island of the AC power flow ([#726](https://github.com/eigenergy/tellegen/pull/726))
- Keep existing error code discriminants by adding island_reference last ([#745](https://github.com/eigenergy/tellegen/pull/745))

## [0.9.0](https://github.com/eigenergy/tellegen/compare/v0.8.4...v0.9.0) - 2026-12-21

### Breaking

- Use PartialEq for solve diagnostics with unserved load ([#704](https://github.com/eigenergy/tellegen/pull/704))
- Preserve branch identities across open windings and unsupplied islands ([#705](https://github.com/eigenergy/tellegen/pull/705))

### Added

- Compare live grid scenarios and diagnose unserved load ([#533](https://github.com/eigenergy/tellegen/pull/533))
- Progress, stopping, starts, soft limits and solver settings ([#517](https://github.com/eigenergy/tellegen/pull/517))
- AC OPF progress, Stop, settings and soft-limit results ([#518](https://github.com/eigenergy/tellegen/pull/518))
- Identify bus couplers from substation connections ([#556](https://github.com/eigenergy/tellegen/pull/556))
- Solve control for the multiconductor OPF and switching (#516) ([#521](https://github.com/eigenergy/tellegen/pull/521))
- Remaining AC OPF settings (limits, objective, accuracy, recovery, threads, log, raw options) ([#522](https://github.com/eigenergy/tellegen/pull/522))
- Show branch loading, demand response and contingency results on the network ([#701](https://github.com/eigenergy/tellegen/pull/701))

### Changed

- Update POUNCE from 0.17.0 to 0.20.0 ([#515](https://github.com/eigenergy/tellegen/pull/515))
- Pass PowerIO modules directly to Tellegen in Python ([#546](https://github.com/eigenergy/tellegen/pull/546))
- Use PowerIO’s format catalog for MCP case discovery ([#558](https://github.com/eigenergy/tellegen/pull/558))
- Calculate branch flows and losses at supplied bus voltages ([#567](https://github.com/eigenergy/tellegen/pull/567))
- Reuse a parsed module across Python case solves ([#572](https://github.com/eigenergy/tellegen/pull/572))
- Validate DC ratings and disconnect converters after island cuts ([#582](https://github.com/eigenergy/tellegen/pull/582))
- Apply solve deadlines during setup and separate progress from accepted results ([#608](https://github.com/eigenergy/tellegen/pull/608))
- Preserve outage identities and check AC voltage diagnostics ([#603](https://github.com/eigenergy/tellegen/pull/603))
- Inspect contingency lists and keep outage details and settings consistent ([#635](https://github.com/eigenergy/tellegen/pull/635))
- Generate and solve distribution feeders in a browser session ([#645](https://github.com/eigenergy/tellegen/pull/645))
- Keep named AC cases and diagnose control and exclusion errors ([#647](https://github.com/eigenergy/tellegen/pull/647))
- Align Python errors for missing and recursive TARA includes ([#666](https://github.com/eigenergy/tellegen/pull/666))
- Reserve DC flow tables for the requested outage range ([#665](https://github.com/eigenergy/tellegen/pull/665))
- Account for the power mismatch tolerance in near-fold voltage slopes ([#664](https://github.com/eigenergy/tellegen/pull/664))
- Verify distribution features and optional reactor boundaries ([#662](https://github.com/eigenergy/tellegen/pull/662))
- Refine the final controlled voltage near an ill-conditioned line opening ([#668](https://github.com/eigenergy/tellegen/pull/668))
- Keep example feeder source names portable ([#678](https://github.com/eigenergy/tellegen/pull/678))
- Keep existing switching results and viewer options usable ([#682](https://github.com/eigenergy/tellegen/pull/682))
- Reuse verified network data when saving hosted analyses ([#696](https://github.com/eigenergy/tellegen/pull/696))
- Keep loads after bare PSS/E RAW section markers with PowerIO 0.12.7 ([#699](https://github.com/eigenergy/tellegen/pull/699))

### Fixed

- Keep results, exports and tool replies with the accepted calculation ([#554](https://github.com/eigenergy/tellegen/pull/554))

## [0.8.4](https://github.com/eigenergy/tellegen/compare/v0.8.3...v0.8.4) - 2026-11-26

### Added

- Solve typed transmission switching problems and restore AC feasibility ([#447](https://github.com/eigenergy/tellegen/pull/447))
- Expose optimal transmission switching, AC restoration and LACOTS gap bounds in Python with PowerIO 0.12.5 ([#450](https://github.com/eigenergy/tellegen/pull/450))
- Support case-voltage starts and expose guarded raw solve requests ([#469](https://github.com/eigenergy/tellegen/pull/469))

### Changed

- Update POUNCE from 0.16.0 to 0.17.0 for AC optimal power flow and transmission switching ([#459](https://github.com/eigenergy/tellegen/pull/459))

### Fixed

- Reject unknown solve edit fields in Rust, Python and the browser ([#468](https://github.com/eigenergy/tellegen/pull/468))

## [0.8.3](https://github.com/eigenergy/tellegen/compare/v0.8.2...v0.8.3) - 2026-11-20

### Changed

- Compare regenerated schemas instead of hashing source files (#439)
- Move to PowerIO 0.12.4 and quick-xml 0.42 (#440)

## [0.8.2](https://github.com/eigenergy/tellegen/compare/v0.8.1...v0.8.2) - 2026-11-19

### Fixed

- Import large OpenDSS cases and report per coil generator dispatch ([#433](https://github.com/eigenergy/tellegen/pull/433))
- Error codes over message text, and fewer copies and scans ([#436](https://github.com/eigenergy/tellegen/pull/436))

## [0.8.1](https://github.com/eigenergy/tellegen/compare/v0.8.0...v0.8.1) - 2026-11-17

### Added

- Objective kind on OPF results, codes on errors, fewer panics ([#404](https://github.com/eigenergy/tellegen/pull/404))

### Changed

- Release and size rules for pull requests, and a validation folder ([#401](https://github.com/eigenergy/tellegen/pull/401))
- Merge pull request #413: preserve objective types in saved study results
- Merge pull request #412: measure and reduce multiconductor preparation costs
- Merge pull request #411: speed up AC OPF and support local sensitivities
- Merge pull request #416: report MC OPF residuals and stopping details
- Merge pull request #420: compare sparse solvers on original and prepared systems
- Merge pull request #421: complete persistent engineering drawings
- Merge pull request #419: validate browser and HTTP responses from Rust records
- Merge pull request #425: qualify general OpenDSS models and explicit written-settings copies
- Merge pull request #426: compare a winding with no path to ground against OpenDSS

## [0.8.0](https://github.com/eigenergy/tellegen/compare/v0.7.1...v0.8.0) - 2026-11-16

### Breaking

- Every network calculation from PowerIO 0.12.1 ([#398](https://github.com/eigenergy/tellegen/pull/398))

### Added

- Solve-mc profile and compact output views ([#389](https://github.com/eigenergy/tellegen/pull/389))
- AC power flow with ZIP and exponential loads ([#391](https://github.com/eigenergy/tellegen/pull/391))
- Select explicit DC OPF branch-susceptance conventions ([#396](https://github.com/eigenergy/tellegen/pull/396))
- RMS dynamic simulation and the Dynamics mode ([#397](https://github.com/eigenergy/tellegen/pull/397))

### Changed

- Bump pounce-nl and pounce-rs to 0.16.0 ([#387](https://github.com/eigenergy/tellegen/pull/387))
- Move to PowerIO 0.12.0 ([#376](https://github.com/eigenergy/tellegen/pull/376))

## [0.7.1](https://github.com/eigenergy/tellegen/compare/v0.7.0...v0.7.1) - 2026-11-13

### Changed

- Pin PowerIO 0.11.11 ([#372](https://github.com/eigenergy/tellegen/pull/372))

### Fixed

- Read a PowerIO 0.12 unlimited rating as no bound in the 0.12 bridge ([#371](https://github.com/eigenergy/tellegen/pull/371))

## [0.7.0](https://github.com/eigenergy/tellegen/compare/v0.6.2...v0.7.0) - 2026-11-10

### Changed

- Preserve synthetic-grid planning state for AC warm starts (#357)
- Add transmission diagrams and substation layouts (#300)
- Add equipment inventories and regulated AC/DC studies (#358)

## [0.6.2](https://github.com/eigenergy/tellegen/compare/v0.6.1...v0.6.2) - 2026-11-07

### Changed

- Preserve stable PowerIO builds and verify candidate compatibility (#347)
- Qualify multiconductor OpenDSS snapshots behind the candidate feature (#317)

## [0.6.1](https://github.com/eigenergy/tellegen/compare/v0.6.0...v0.6.1) - 2026-11-07

### Added

- Add experimental native multiconductor IVR OPF (mc-opf feature) ([#337](https://github.com/eigenergy/tellegen/pull/337))

### Changed

- Add common calculation settings across interfaces and hosted distribution cases ([#341](https://github.com/eigenergy/tellegen/pull/341))

### Fixed

- Reject incomplete imports and resolve bus identities consistently ([#336](https://github.com/eigenergy/tellegen/pull/336))

## [0.6.0](https://github.com/eigenergy/tellegen/compare/v0.5.0...v0.6.0) - 2026-11-06

### Other

- Keep the multiconductor result types open to new fields
- Merge pull request #302 from eigenergy/release/crate-0.6.0
- Version the tellegen crate and Python wheel 0.6.0
- Merge upstream main into multiconductor solver settings
- Hand whole-network views the multiconductor result as columns
- Keep multiconductor case inputs parsed in the engine
- Gate the AC model HVDC test on the sensitivity feature
- Carry in-service HVDC lines as fixed injections in the balanced solvers

## [0.5.0](https://github.com/eigenergy/tellegen/compare/v0.4.0...v0.5.0) - 2026-10-28

Released with `@tellegen/engine` 0.4.4.

### Added

- Networks with several islands solve, each island against its own
  reference, in the DC OPF, the DC and AC power flows, and SOCWR. An island
  with no in-service generator is de-energized, an island that states no
  reference gets one at its largest generator, and `SolveResponse.diagnostics`
  reports each such decision. Each island clears at its own price.
  ([#172](https://github.com/eigenergy/tellegen/pull/172))
- DC OPF requests carry linear constraints over branch flows, bus injections
  and generator outputs (`SolveRequest.constraints`), the textbook form of an
  interface or transfer limit. `SolveResponse.constraints` reports each one in
  request order, `ProblemCaps.constraints` lists the term kinds a formulation
  accepts, and DC OPF sensitivities differentiate with them and with respect
  to their limits.
  ([#170](https://github.com/eigenergy/tellegen/pull/170),
  [#175](https://github.com/eigenergy/tellegen/pull/175))
- DC OPF limit options (`SolveRequest.limits`): drop angle difference rows,
  enforce all, rated or listed thermal limits, or find the binding thermal
  limits lazily. A lazy solve adds violated and near-binding limits until
  none is violated, and `SolveResponse.limit_rounds` reports each round.
  ([#173](https://github.com/eigenergy/tellegen/pull/173))
- The AC power flow can start from the case's stored state
  (`SolveRequest.start`: `flat`, the default, or `case`), falling back to the
  flat start when that does not converge, and accepts a nonzero reference
  angle. ([#171](https://github.com/eigenergy/tellegen/pull/171))
- `tellegen::schematic` lays out multiconductor graphs.
  ([#228](https://github.com/eigenergy/tellegen/pull/228))

### Changed

- [**breaking**] `SolveRequest`, `SolveResponse` and `ProblemCaps` gain the
  public fields above, and the exhaustive `Iterations` enum gains `Nlp` for
  the exact AC OPF's diagnostics. Struct literals and exhaustive matches must
  add them.
- DC OPF programs carry only the rows they enforce: an inactive limit gets no
  row, and a bus that cannot shed gets no shedding variable. A solve that ends
  in a Clarabel numerical error retries once with more regularization. PGLib's
  78,484-bus case now solves.
  ([#173](https://github.com/eigenergy/tellegen/pull/173))
- The `acopf` feature uses POUNCE 0.13.0 from crates.io, with its multi-pass
  restoration and retry ladder; a promoted recovery is validated
  independently and reported with its provenance.
  ([#194](https://github.com/eigenergy/tellegen/pull/194))
- Built against PowerIO 0.11.7 (0.4.0 used 0.11.6). OpenDSS feeders carry the
  circuit's source impedance, so the graph gains an internal source bus and
  its impedance line. An AC power flow built from a network with HVDC lines
  includes their scheduled transfers as fixed bus injections; the DC OPF and
  DC power flow still leave them out.
  ([#254](https://github.com/eigenergy/tellegen/pull/254))

## [0.4.0](https://github.com/eigenergy/tellegen/compare/v0.3.0...v0.4.0) - 2026-10-24

Released with `@tellegen/engine` and `@tellegen/svelte` 0.4.0.

### Changed

- [**breaking**] A multiconductor session edit is constant-size.
  `McPfSession::replace_load_powers` returns the `McPfSummary` of the new
  operating point instead of the full result, and `McPfSession::result` and
  `McPfSession::instance` are removed. Call `build_result()` for the full
  terminal and equipment result, `detail()` for one bus and a page of
  equipment ports, and `base_instance()` or `edited_instance()` for the
  instance. ([#154](https://github.com/eigenergy/tellegen/pull/154))
- Built against PowerIO 0.11.6 (0.3.0 used 0.11.1), with PowerIO's `sincal`
  feature off, so no bundled SQLite reaches the build. PSS/E cases read
  closer to how PSS/E defines them: the load `YQ` sign and distributed
  generation, the two-winding magnetizing admittance at bus I, impedance
  scaling for a winding 2 ratio other than one, per-winding three-winding
  status and ratings, and switched shunt `MODSW`. MATPOWER cases that convert
  units after their literal data read with the converted values. Solves of
  such cases change. ([#195](https://github.com/eigenergy/tellegen/pull/195),
  [#203](https://github.com/eigenergy/tellegen/pull/203))

### Other

- Centre-tap transformer regression fixtures against OpenDSS, including a
  case that exercises the neutral impedance.
  ([#142](https://github.com/eigenergy/tellegen/pull/142))
- The README cites the ACM DXConf 2026 paper by its published title and
  states the MIT license.

## [0.3.0](https://github.com/eigenergy/tellegen/compare/v0.2.0...v0.3.0) - 2026-09-23

The release that accompanies the ACM DXConf 2026 paper *Interactive Power Flow
in the Browser* ([doi:10.1145/3847238.3849038](https://doi.org/10.1145/3847238.3849038)).

### Added

- Multiconductor AC power flow (`mc-pf` feature): a fixed-point current-injection
  solver for unbalanced distribution networks from OpenDSS, PMD JSON, and BMOPF
  inputs, with explicit neutral conductors, finite-leakage transformers, the
  OpenDSS load-voltage envelope, and fixed regulators. Terminal voltages,
  currents, and powers are compared with OpenDSS in CI. By Frederik Geth.
- Phase-to-phase single-phase and centre-tap transformers, assembled as a
  coupled three-winding primitive with winding polarity, fixed taps, excitation
  shunts, and floating, solid, or impedance-grounded centre taps. Arbitrary
  multiwinding transformers are still rejected. By Frederik Geth (#128).
- `McPfSession`: a retained session that keeps the prepared network, frozen
  compensation matrix, sparse LU, and last converged voltage, so per-load P/Q
  edits re-solve warm with one factorization. By Frederik Geth (#129).
- Persistent Studies with composable objectives and bounded exploration;
  *(studies)* persist demand adjustments and restore original network data.
- Study operations (`study_ops`) and a filesystem Study store shared by the
  CLI, the browser, and the new Python binding (`crates/tellegen-py`, not
  published to crates.io). By Qian Zhang (#133).

### Changed

- [**breaking**] The PowerIO 0.11 input contract is documented and required:
  portable electrical modules use PowerIO IR generation 2 through the PowerIO
  module API, for OPF and capacity planning alike. Depends on PowerIO 0.11.
- Study content IDs and preparation hashes use sha2 0.11 and stay available in
  reduced-feature builds.

### Fixed

- Saved distribution selection, feature-gated builds, and SHA-256 preparation
  IDs.
- Centre-tap terminal maps are refused when no neutral or earth convention
  identifies the centre tap, instead of lowering to an unchecked orientation.

## [0.2.0](https://github.com/eigenergy/tellegen/compare/v0.1.1...v0.2.0) - 2026-08-23

### Added

- [**breaking**] mark DcNetwork non-exhaustive

### Other

- Give every changelog a single owner
- Close core model findings: two panics and a wrong answer from untrusted case data
- Close review findings on the stacked release work
- Format and lint final PowerIO model changes
- Close final model and study review findings
- Close remaining PowerIO model invariants
- Reject ambiguous canonical element identities
- preserve final stack review fixes
- Automate release and deployment recovery
- Format PowerIO model changes
- Close release and deployment blockers
- Add trusted release engineering
- Consume PowerIO 0.9 byte and DC contracts
- Repin powerio, following its field renames and non-finite float spelling
- Upgrade to powerio 0.9
