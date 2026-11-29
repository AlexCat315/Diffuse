import { capability, definePlugin } from "../../../../PluginSDK/src/index.ts";

export default definePlugin({ capabilities: {
  "language-server": capability({ record: { request: "string" } }, ({ request }, context) =>
    context.query("cove:process/host", JSON.parse(request))),
  tasks: capability({ record: { request: "string", stdout: "string" } }, ({ request }, context) =>
    context.query("cove:process/host", JSON.parse(request).process)),
} });
