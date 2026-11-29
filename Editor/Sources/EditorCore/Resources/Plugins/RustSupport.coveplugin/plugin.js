// @bun
// PluginSDK/src/index.ts
function capability(input, run, metadata = {}) {
  return { input, run, ...metadata };
}
function definePlugin(plugin) {
  return plugin;
}

// Editor/Plugins/RustSupport/src/index.ts
var src_default = definePlugin({ capabilities: {
  "language-server": capability({ record: { request: "string" } }, ({ request }, context) => context.query("cove:process/host", JSON.parse(request))),
  tasks: capability({ record: { request: "string", stdout: "string" } }, ({ request }, context) => context.query("cove:process/host", JSON.parse(request).process))
} });
export {
  src_default as default
};
