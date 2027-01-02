import {
  createTellegenDebugTool,
  createTellegenPlanningTools,
  selectedStudyTools,
  createTellegenTools,
  DISTRIBUTION_TIME_TOOL_NAMES,
  WATER_TOOL_NAMES,
  DEFAULT_OUTPUT_BUDGET,
  DEFAULT_TOOL_TIMEOUT_MS,
  type CreateTellegenToolsOptions,
} from "./tools.js";
import {
  TellegenRegistrationError,
  type ModelContextLike,
  type RegistrationHandle,
  type TellegenToolDefinition,
  type TellegenWebMcpAdapter,
} from "./types.js";
import { follow, interruptible, observe, snapshot, type TellegenAuthorization } from "./guard.js";
import { hostTools, type TellegenHostOptions } from "./host.js";

export interface RegisterOptions extends CreateTellegenToolsOptions {
  signal?: AbortSignal;
  /** Check the same live grant before adapter access and response delivery. */
  authorize?: TellegenAuthorization;
  /** Reports a dynamic registration error, then `null` after a later retry succeeds. */
  onRegistrationError?: (error: Error | null) => void;
  /** Reports the registered tool names whenever a tool that registers on its own (dynamics,
   * capacity planning) comes or goes. */
  onToolsChange?: (names: string[]) => void;
  /**
   * Origins, other than this document's, allowed to discover and call the
   * tools: for example the page that embeds tellegen in an iframe. The
   * embedding page must also opt in from its side. Omit to keep the tools
   * same-origin.
   */
  exposedTo?: string[];
  /**
   * Register `inspect_webmcp_registration`, a read-only tool annotated
   * `debugging` that reports the registered tools, the last registration
   * error and the WebMCP features the browser offers. Defaults to false.
   */
  debugTool?: boolean;
}

function asError(error: unknown): Error {
  return error instanceof Error ? error : new Error(String(error));
}

/** The optional WebMCP features a model context offers. */
export function modelContextFeatures(modelContext: ModelContextLike): Record<string, boolean> {
  const has = (name: string) =>
    typeof (modelContext as unknown as Record<string, unknown>)[name] === "function";
  return {
    register_tool: has("registerTool"),
    get_tools: has("getTools"),
    execute_tool: has("executeTool"),
    events: has("addEventListener"),
  };
}

const unavailable = () =>
  Promise.resolve({
    ok: false as const,
    error: { code: "CANCELLED", message: "Tool is unavailable." },
  });

// A browser may retain the descriptor after withdrawal. Release the adapter,
// policy and activity callbacks held by its invocation closure.
function revocable(
  signal: AbortSignal,
  invoke: TellegenToolDefinition["execute"] | undefined,
): TellegenToolDefinition["execute"] {
  signal.addEventListener(
    "abort",
    () => {
      invoke = undefined;
    },
    { once: true },
  );
  return (input, options) => invoke?.(input, options) ?? unavailable();
}

interface DynamicGroup {
  tools: TellegenToolDefinition[];
  available: () => boolean;
  controller?: AbortController;
  live?: boolean;
  error?: Error;
  pending?: Promise<void>;
}

/** Register only the named built-ins and additional host tools. */
export async function registerTellegenHost(
  context: ModelContextLike | null,
  options: TellegenHostOptions,
): Promise<RegistrationHandle> {
  if (!context) return unsupported();
  const settings = { ...options };
  const { adapter, custom, selection } = hostTools(settings);
  return register(context, adapter, settings, selection, custom);
}

/** Preserve the complete adapter-driven tool set for existing hosts. */
export async function registerTellegenWebMcp(
  context: ModelContextLike,
  adapter: TellegenWebMcpAdapter,
  options: RegisterOptions = {},
): Promise<RegistrationHandle> {
  return register(context, adapter, options);
}

async function register(
  context: ModelContextLike,
  adapter: TellegenWebMcpAdapter,
  options: RegisterOptions,
  selection?: Set<string>,
  custom: TellegenToolDefinition[] = [],
): Promise<RegistrationHandle> {
  const lifecycle = new AbortController();
  const { authorize } = options;
  const signal = follow(options.signal);
  const exposedTo = options.exposedTo ? [...options.exposedTo] : undefined;
  const groups: DynamicGroup[] = [];
  const unsubscribers: (() => void)[] = [];
  const tools: TellegenToolDefinition[] = [];
  let registrationError: Error | null = null;
  const allNames = () =>
    lifecycle.signal.aborted
      ? []
      : [...tools, ...groups.filter((group) => group.live).flatMap((group) => group.tools)].map(
          (tool) => tool.name,
        );

  function drop(group: DynamicGroup) {
    const old = group.controller;
    group.controller = undefined;
    group.live = false;
    group.error = undefined;
    group.pending = undefined;
    old?.abort();
  }

  function dispose() {
    if (lifecycle.signal.aborted) return;
    lifecycle.abort();
    signal?.removeEventListener("abort", dispose);
    for (const group of groups) drop(group);
    for (const unsubscribe of unsubscribers) {
      try {
        unsubscribe();
      } catch {
        /* Continue cleaning up the other listeners. */
      }
    }
  }

  // An incomplete batch must never expose a callable descriptor. Capture each
  // registration's signal in the closure so a retained tool stays withdrawn.
  async function publish(batch: TellegenToolDefinition[], registration: AbortSignal) {
    let ready = false;
    for (const tool of batch) {
      if (registration.aborted || lifecycle.signal.aborted) return;
      const schemas = { inputSchema: tool.inputSchema, outputSchema: tool.outputSchema };
      const scope = {
        lifecycle: lifecycle.signal,
        registration,
        authorize,
        strict: !!selection,
        ...(authorize ? snapshot(schemas, "INVALID_CONFIGURATION") : schemas),
      };
      const descriptor: TellegenToolDefinition = {
        ...tool,
        execute: revocable(registration, (input, options) => {
          if (!ready || registration.aborted || lifecycle.signal.aborted) return unavailable();
          const call = { signal: options?.signal, scope };
          return tool.execute(input, call);
        }),
      };
      try {
        await interruptible(
          registration,
          context.registerTool(descriptor, {
            signal: registration,
            ...(exposedTo ? { exposedTo: [...exposedTo] } : {}),
          }),
        );
      } catch (error) {
        if (registration.aborted || lifecycle.signal.aborted) return;
        throw new TellegenRegistrationError(tool.name, error);
      }
    }
    ready = true;
  }

  function notify() {
    if (lifecycle.signal.aborted) return;
    const next = groups.find((group) => group.error)?.error ?? null;
    if (next !== registrationError) {
      registrationError = next;
      void observe(options.onRegistrationError, next);
    }
    if (!lifecycle.signal.aborted) void observe(options.onToolsChange, allNames());
  }

  async function update(group: DynamicGroup) {
    if (lifecycle.signal.aborted) return;
    let current: AbortController | undefined;
    try {
      if (!group.available()) {
        if (!group.controller && !group.error) return;
        drop(group);
      } else {
        // The first update owns failure handling. Later availability pulses
        // wait for it without reporting the same rejection twice.
        if (group.controller || lifecycle.signal.aborted) return group.pending?.catch(() => {});
        current = group.controller = new AbortController();
        group.pending = publish(group.tools, current.signal);
        await group.pending;
        if (current.signal.aborted || lifecycle.signal.aborted) return;
        group.pending = undefined;
        group.live = true;
        group.error = undefined;
      }
    } catch (error) {
      if (current?.signal.aborted || lifecycle.signal.aborted) return;
      drop(group);
      group.error = asError(error);
    }
    notify();
  }

  const handle: RegistrationHandle = {
    supported: true,
    get toolNames() {
      return allNames();
    },
    get registrationError() {
      return registrationError;
    },
    dispose,
  };
  if (signal?.aborted) {
    dispose();
    return handle;
  }
  signal?.addEventListener("abort", dispose, { once: true });

  try {
    const selected = (tool: TellegenToolDefinition) => !selection || selection.has(tool.name);
    const general = createTellegenTools(adapter, options).filter(selected);
    const dynamics = general.filter((tool) => tool.name === "simulate_dynamics" && adapter.dynamicsAvailable);
    const water = adapter.water;
    const waterTools = general.filter((tool) => WATER_TOOL_NAMES.includes(tool.name));
    const time = adapter.distributionTime;
    const timeTools = general.filter((tool) => DISTRIBUTION_TIME_TOOL_NAMES.includes(tool.name));
    const conditional = [...dynamics, ...waterTools, ...timeTools];
    tools.push(...general.filter((tool) => !conditional.includes(tool)));
    if (adapter.studies) tools.push(...selectedStudyTools(adapter.studies, options, selection));
    tools.push(...custom);
    if (!selection && options.debugTool)
      tools.push(
        createTellegenDebugTool(
          () => ({
            tools: allNames(),
            registration_error: registrationError?.message ?? null,
            exposed_to: exposedTo ?? [],
            output_budget: options.outputBudget ?? DEFAULT_OUTPUT_BUDGET,
            timeout_ms: options.timeoutMs ?? DEFAULT_TOOL_TIMEOUT_MS,
            model_context: modelContextFeatures(context),
          }),
          options,
        ),
      );

    if (dynamics.length) groups.push({ tools: dynamics, available: () => adapter.dynamicsAvailable!() });
    if (water && waterTools.length)
      groups.push({ tools: waterTools, available: () => water.available() });
    if (time && timeTools.length)
      groups.push({ tools: timeTools, available: () => time.available() });
    const independentGroups = groups.length;
    const planning = adapter.planning;
    if (planning) {
      const { planning: plan, proposal } = createTellegenPlanningTools(planning, options);
      if (plan.some(selected)) groups.push({ tools: plan, available: () => planning.planningAvailable() });
      if (proposal.some(selected))
        groups.push({
          tools: proposal,
          available: () => planning.planningAvailable() && planning.proposalAvailable(),
        });
    }
    await publish(tools, lifecycle.signal);
    const refresh = () => Promise.all(groups.map(update));
    const subscribe = (listen?: (listener: () => void) => () => void) => {
      if (!listen || lifecycle.signal.aborted) return;
      const unsubscribe = listen(() => {
        void refresh();
      });
      if (lifecycle.signal.aborted) unsubscribe();
      else unsubscribers.push(unsubscribe);
    };
    if (dynamics.length) subscribe(adapter.onDynamicsAvailabilityChange?.bind(adapter));
    if (water && waterTools.length) subscribe(water.onAvailabilityChange?.bind(water));
    if (time && timeTools.length) subscribe(time.onAvailabilityChange?.bind(time));
    if (planning && groups.length > independentGroups) subscribe(planning.onAvailabilityChange.bind(planning));
    await refresh();
    return handle;
  } catch (error) {
    dispose();
    throw error;
  }
}

/** Feature-detect the current document without adding a browser-global fallback. */
export function documentModelContext(document: Document): ModelContextLike | null {
  try {
    const candidate = (document as Document & { modelContext?: ModelContextLike }).modelContext;
    return candidate && typeof candidate.registerTool === "function" ? candidate : null;
  } catch {
    // A browser may expose a getter but deny this document access.
    return null;
  }
}

/** Progressive enhancement helper. Unsupported browsers receive a no-op handle. */
export async function registerDocumentTellegenWebMcp(
  document: Document,
  adapter: TellegenWebMcpAdapter,
  options: RegisterOptions = {},
): Promise<RegistrationHandle> {
  const modelContext = documentModelContext(document);
  if (!modelContext) return unsupported();
  return registerTellegenWebMcp(modelContext, adapter, options);
}

function unsupported(): RegistrationHandle {
  return { supported: false, toolNames: [], registrationError: null, dispose() {} };
}
