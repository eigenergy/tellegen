import type { EngineErrorCode } from "./generated/api-types.js";

export const CONTINGENCY_PROTOCOL = 1;

export type ContingencyOperation =
  | { op: "support"; wasmUrl?: string }
  | { op: "parse_list"; wasmUrl?: string; settings: string }
  | { op: "open"; wasmUrl?: string; module: string; settings: string }
  | { op: "operating_point" }
  | { op: "continuation"; settings: string }
  | { op: "detail"; target: string; verify: boolean }
  | { op: "screen"; start: number; length: number };

export type ContingencyWorkerRequest = ContingencyOperation & {
  id: number;
  version: number;
};

export interface ContingencyPacket {
  bytes: Uint8Array;
  values?: Float64Array;
}

export type ContingencyWorkerResponse = { id: number; version: number } & (
  | { progress: { completed: number; total: number } }
  | ({ ok: true } & ContingencyPacket)
  | { ok: false; error: string; code?: EngineErrorCode; fatal: boolean }
);

export interface ContingencyWorkerLike {
  onmessage: ((event: MessageEvent<ContingencyWorkerResponse>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
  onmessageerror?: ((event: MessageEvent) => void) | null;
  postMessage(message: ContingencyWorkerRequest): void;
  terminate(): void;
}
