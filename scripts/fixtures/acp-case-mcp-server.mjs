import { createInterface } from "node:readline";

const send = (id, result) => process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id, result })}\n`);
const tool = { name: "echo", description: "Echoes.", inputSchema: { type: "object", properties: { text: { type: "string" } } } };

createInterface({ input: process.stdin }).on("line", (line) => {
  if (!line.trim()) return;
  const { id, method, params } = JSON.parse(line);
  if (id === undefined) return;
  if (method === "initialize")
    send(id, { protocolVersion: params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "case", version: "1" } });
  else if (method === "tools/list") send(id, { tools: [tool] });
  else if (method === "tools/call") send(id, { content: [{ type: "text", text: `echo ${params.arguments?.text ?? ""}` }] });
  else send(id, {});
});
