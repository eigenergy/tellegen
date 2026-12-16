// Generated from Rust by distribution_schema and generate-synth-types.mjs.

export type DistributionCheck = { "converged": boolean; "demand": DistributionDemand; "head_a": [number, number, number]; /** Maximum deviation of phase current magnitudes from their mean, in percent. Undefined when there is no phase current. */ "head_unbalance_pct"?: number | null; "iterations": number; "kcl_residual_a": number; /** Lines represented by more than six equivalent parallel runs. */ "large_bundles": number; "line": DistributionLimit; "max_service": DistributionVoltage; "min_service": DistributionVoltage; "original_loads": boolean; "winding": DistributionLimit; };

export type DistributionCorrection = { "after_check": number; "bus": string; "lines": number; "reason": DistributionReason; "transformer"?: string | null; };

export type DistributionDemand = ({ "fraction": number; }) | ({ "hour": number; });

export type DistributionFeederReport = { /** Chronological. A change invalidates both prior operating points. */ "checks": Array<DistributionCheck>; "corrections": Array<DistributionCorrection>; "customers": number; "feeder": number; "passed": boolean; "peak_kw": number; "station": number; "stopped"?: string | null; };

export type DistributionLimit = { "actual": number; "bus": string; "element": string; "quantity": DistributionQuantity; "rating": number; "ratio": number; "terminal": string; };

export type DistributionProgress = ({ "stage": "inputs"; }) | ({ "stage": "territories"; }) | ({ "feeder": number; "stage": "route"; }) | ({ "feeder": number; "revision": number; "stage": "peak"; }) | ({ "feeder": number; "revision": number; "stage": "light"; }) | ({ "stage": "done"; }) | ({ "stage": "failed"; });

export type DistributionQuantity = "current_a" | "apparent_va";

export type DistributionReason = "low_voltage" | "line_current" | "winding_rating";

export type DistributionReport = { "feeders": Array<DistributionFeederReport>; "heuristics": Array<string>; "limitations": Array<string>; "osm": OsmProvenance; "passed": boolean; "powerio_version": string; "request": DistributionRequest; "stations": Array<DistributionStation>; "synth_version": string; "upstream_sites_sha256"?: string | null; };

export type DistributionRequest = { "region": Region; "seed": number; "settings"?: DistributionSettings; };

export type DistributionSettings = { "feeder_kw"?: number; /** Low side where no supported distribution voltage is tagged. */ "primary_kv"?: number; /** Capacity of each station, including synthetic ones. */ "station_kw"?: number; };

export type DistributionStation = { "high_kv"?: number | null; "peak_kw": number; "position": [number, number]; "primary_kv": number; "primary_tagged": boolean; "source": DistributionStationSource; "vertex": number; };

export type DistributionStationSource = ("synthetic") | ({ "bus": number; }) | ({ "osm": { "id": number; "kind": string; }; });

export type DistributionVoltage = { "bus": string; "nominal_v": number; "pair": [string, string]; "pu": number; "volts": number; };

export type OsmProvenance = { /** The Overpass answer's `osm3s.copyright` notice: the licence (ODbL) the data was served under. */ "copyright"?: string | null; "counts": { [key: string]: number; }; "document_sha256": string; "elements": number; "generator": string; /** The SPDX identifier of the licence `copyright` names, when it is one tellegen recognizes (`ODbL-1.0`). The notice itself stays in `copyright`. */ "licence"?: string | null; "timestamp_osm_base"?: string | null; };

export type Region = { /** GeoJSON geometry object (`{"type":"Polygon","coordinates":[...]}`). */ "geometry": unknown; "label"?: string; };
