// TypeScript declarations from a JSON Schema's `$defs`, for the records the
// Rust crates derive with schemars. Shared by the RMS, water and distribution generators.

/** The TypeScript type of one schema node; `label` names the schema in
 * errors. */
export function schemaType(node, label) {
  const type = (n) => schemaType(n, label);
  if (node === true) return "unknown";
  if (node === false) return "never";
  if (node.$ref) {
    if (!node.$ref.startsWith("#/$defs/")) throw new Error(`Unsupported schema reference ${node.$ref}`);
    return node.$ref.slice(8);
  }
  if ("const" in node) return JSON.stringify(node.const);
  if (node.enum) return node.enum.map((x) => JSON.stringify(x)).join(" | ");
  const union = node.oneOf ?? node.anyOf;
  if (union) {
    const parts = union.map((x) => `(${type(x)})`);
    // A tagged variant's own properties sit beside its oneOf.
    if (node.properties) return `(${parts.join(" | ")}) & ${type({ ...node, oneOf: undefined, anyOf: undefined, type: "object" })}`;
    return parts.join(" | ");
  }
  if (node.allOf) return node.allOf.map((x) => `(${type(x)})`).join(" & ");
  if (Array.isArray(node.type)) return node.type.map((t) => type({ ...node, type: t })).join(" | ");
  switch (node.type) {
    case "null": return "null";
    case "boolean": return "boolean";
    case "integer": case "number": return "number";
    case "string": return "string";
    case "array": {
      if (node.prefixItems) return `[${node.prefixItems.map(type).join(", ")}]`;
      return `Array<${type(node.items ?? true)}>`;
    }
    case "object": {
      const fields = Object.entries(node.properties ?? {}).map(
        ([key, value]) => `${JSON.stringify(key)}${node.required?.includes(key) ? "" : "?"}: ${type(value)};`,
      );
      if (node.additionalProperties && node.additionalProperties !== false) fields.push(`[key: string]: ${type(node.additionalProperties)};`);
      return `{ ${fields.join(" ")} }`;
    }
    default:
      if (Object.keys(node).every((key) => ["description", "title", "default"].includes(key))) return "unknown";
      throw new Error(`Unsupported ${label} schema node: ${JSON.stringify(node)}`);
  }
}

/** One exported type per `$defs` entry, with its description as a doc
 * comment. */
export function schemaDefinitions(schema, label) {
  return Object.entries(schema.$defs).map(([name, definition]) => {
    const doc = definition.description ? `/** ${definition.description.replace(/\*\//g, "*\\/").split("\n").join("\n * ")} */\n` : "";
    return `${doc}export type ${name} = ${schemaType(definition, label)};`;
  });
}
