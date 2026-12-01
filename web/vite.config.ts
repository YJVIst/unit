import { defineConfig } from "vite";

export default defineConfig({
  build: {
    sourcemap: false,
    rollupOptions: {
      output: {
        onlyExplicitManualChunks: true,
        manualChunks(id) {
          const path = id.replaceAll("\\", "/");
          if (path.includes("/src/support/")) return "support";
          if (
            path.includes("/src/admin/") ||
            path.endsWith("/protocol/node-options.json")
          )
            return "admin";
        },
        chunkFileNames: (chunk) =>
          chunk.name === "admin"
            ? "admin-assets/[name]-[hash].js"
            : chunk.name === "support"
              ? "support-assets/[name]-[hash].js"
              : "assets/[name]-[hash].js",
      },
    },
  },
  plugins: [
    {
      name: "verify-admin-resource-boundary",
      generateBundle(_, bundle) {
        for (const [file, item] of Object.entries(bundle)) {
          if (item.type !== "chunk") continue;
          const privateModule = Object.keys(item.modules).some((id) =>
            id.replaceAll("\\", "/").includes("/src/admin/"),
          );
          if (privateModule && !file.startsWith("admin-assets/"))
            this.error(`Administrator module in public asset: ${file}`);
          const supportModule = Object.keys(item.modules).some((id) =>
            id.replaceAll("\\", "/").includes("/src/support/"),
          );
          if (supportModule && !file.startsWith("support-assets/"))
            this.error(`Support module in public asset: ${file}`);
        }
      },
    },
  ],
});
