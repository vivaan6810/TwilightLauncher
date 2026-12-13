import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const loaderProxy = {
  "/api-neoforge": {
    target: "https://maven.neoforged.net",
    changeOrigin: true,
    rewrite: (p: string) => p.replace(/^\/api-neoforge/, ""),
  },
  "/api-forge": {
    target: "https://files.minecraftforge.net",
    changeOrigin: true,
    rewrite: (p: string) => p.replace(/^\/api-forge/, ""),
  },
};

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: "0.0.0.0",
    port: 1420,
    strictPort: true,
    allowedHosts: true,
    proxy: loaderProxy,
  },
  preview: {
    host: "0.0.0.0",
    port: 1420,
    allowedHosts: true,
    proxy: loaderProxy,
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    // Tauri ships a fixed, modern WebView (WebKitGTK / WebView2), so nothing
    // here needs transpiling down to older syntax.
    target: "es2022",
    minify: "esbuild",
    sourcemap: false,
    rollupOptions: {
      output: {
        // Keep the libraries that change rarely in their own chunks: the entry
        // shrinks, and a launcher update does not invalidate React or the
        // animation library in the webview cache.
        manualChunks(id: string) {
          if (!id.includes("node_modules")) return undefined;
          if (id.includes("framer-motion") || id.includes("motion-dom") || id.includes("motion-utils")) return "motion";
          if (id.includes("react") || id.includes("scheduler")) return "react";
          if (id.includes("lucide-react")) return "icons";
          return undefined;
        },
      },
    },
  },
});
