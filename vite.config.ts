/// <reference types="vitest/config" />
import { resolve } from "node:path";
import react from "@vitejs/plugin-react";
import { tanstackRouter } from "@tanstack/router-plugin/vite";
import { defineConfig, type Plugin } from "vite";
import * as os from "node:os";

const isDebug = !!process.env.TAURI_ENV_DEBUG;
const host = process.env.TAURI_DEV_HOST;

/**
 * Fork (sezione web): con `pnpm dev` compila in sottofondo, e ricompila a ogni modifica, la
 * pagina web in `dist-web/`, che l'app serve al telefono al posto dei file di sviluppo (34 MB
 * non compressi, troppo lenti sul telefono).
 */
function webBundle(): Plugin {
    return {
        name: "en-croissant-web-bundle",
        apply: "serve",
        configureServer(server) {
            if (process.env.VITEST) return;
            // Quando Vite si riavvia (per esempio cambiando questo file) si chiude la compilazione
            // vecchia: ne resta sempre una sola.
            let watcher: { close: () => Promise<void> } | undefined;
            let closed = false;
            server.httpServer?.once("close", () => {
                closed = true;
                void watcher?.close();
            });
            import("vite")
                .then(({ build }) =>
                    build({
                        configFile: resolve(import.meta.dirname, "vite.config.ts"),
                        mode: "web",
                        logLevel: "warn",
                        build: { watch: {} },
                    }),
                )
                .then((result) => {
                    if (!("close" in result)) return;
                    watcher = result;
                    if (closed) void watcher.close();
                })
                .catch((e) => console.warn("Sezione web: compilazione non riuscita", e));
        },
    };
}

// https://vitejs.dev/config/
export default defineConfig(({ mode }) => {
    // Fork: solo la pagina web, compilata per il telefono (vedi webBundle).
    if (mode === "web") {
        return {
            plugins: [react()],
            publicDir: false,
            build: {
                outDir: "dist-web",
                emptyOutDir: true,
                minify: "esbuild",
                sourcemap: false,
                target: "safari15",
                reportCompressedSize: false,
                chunkSizeWarningLimit: 4000,
                rollupOptions: {
                    input: { web: resolve(import.meta.dirname, "web.html") },
                },
            },
            resolve: {
                alias: {
                    "@": resolve(import.meta.dirname, "./src"),
                },
            },
            define: {
                "import.meta.env.VITE_PLATFORM": JSON.stringify(os.platform()),
            },
        };
    }
    return {
        plugins: [
            tanstackRouter({
                target: "react",
            }),
            react({ compiler: true }),
            webBundle(),
        ],
        server: {
            port: 1420,
            strictPort: true,
            host: host || false,
            hmr: host
                ? {
                      protocol: "ws",
                      host,
                      port: 1421,
                  }
                : undefined,
            watch: {
                ignored: ["**/src-tauri/**"],
            },
        },
        build: {
            minify: isDebug ? false : "esbuild",
            sourcemap: isDebug ? "inline" : false,
            target: process.env.TAURI_ENV_PLATFORM == "windows" ? "chrome105" : "safari13",
            // Fork: seconda pagina, la sezione web (servita dall'app al telefono e al PC).
            rollupOptions: {
                input: {
                    main: resolve(import.meta.dirname, "index.html"),
                    web: resolve(import.meta.dirname, "web.html"),
                },
            },
        },
        resolve: {
            alias: {
                "@": resolve(import.meta.dirname, "./src"),
            },
        },
        test: {
            environment: "jsdom",
        },
        define: {
            "import.meta.env.VITE_PLATFORM": JSON.stringify(os.platform()),
        },
    };
});
