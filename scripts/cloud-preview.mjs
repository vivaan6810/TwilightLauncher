// A browser-only launcher with disposable IPC fixtures. Never run inside Tauri.
import { createServer } from "vite";
const server = await createServer({
  define: { __CLOUD_PREVIEW__: "true" },
  server: { hmr: false, host: "127.0.0.1", allowedHosts: [], cors: false, port: 1421, strictPort: true },
  plugins: [{
    name: "local-desktop-fixtures",
    transformIndexHtml() {
      return ["desktop", "cloud"].map(name => ({
        tag: "script", attrs: { src: "/tests/fixtures/" + name + ".js" }, injectTo: "head-prepend"
      }));
    }
  }]
});
await server.listen();
console.log("Local cloud simulation. Use disposable data only.");
server.printUrls();
