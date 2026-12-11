// Fork (sezione web): valutazione di Stockfish sulle posizioni senza valutazione nella partita
// (partite non analizzate e mosse provate sulla scacchiera). Gira sul Mac con lo stesso comando
// del report (analyze_game su una sola posizione), che salva anche le linee nell'archivio delle
// analisi. Una posizione alla volta, prima quelle chieste per ultime; i risultati restano in
// memoria finché la pagina è aperta.
import { useSyncExternalStore } from "react";
import { commands, type ScoreValue } from "@/bindings";
import type { LocalEngine } from "@/utils/engines";

/** Profondità: circa mezzo secondo per posizione sul Mac. */
const DEPTH = 18;

export type EngineEval = {
    /** Dal lato del Bianco; null nelle posizioni finite (matto, stallo). */
    score: ScoreValue | null;
    /** Linea migliore in SAN (le prime mosse). */
    line: string[];
    depth: number;
};

const cache = new Map<string, EngineEval>();
let wanted: string[] = [];
let running: string | null = null;
let engineRef: LocalEngine | null = null;
let version = 0;
const listeners = new Set<() => void>();

function notify() {
    version++;
    for (const l of listeners) l();
}

function subscribe(listener: () => void) {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

/** Posizioni da valutare adesso (sostituisce le richieste precedenti non ancora partite). */
export function requestEvals(engine: LocalEngine, fens: string[]) {
    engineRef = engine;
    wanted = fens.filter((f) => !cache.has(f) && f !== running);
    void pump();
}

async function pump() {
    if (running || !engineRef) return;
    const fen = wanted.shift();
    if (!fen) return;
    const engine = engineRef;
    running = fen;
    notify();
    try {
        // Una tabella hash piccola: il motore parte più in fretta e la posizione è una sola.
        const uciOptions = (engine.settings ?? []).map((s) => ({
            name: s.name,
            value: s.name === "Hash" ? "64" : (s.value?.toString() ?? ""),
        }));
        const res = await commands.analyzeGame(
            "web_eval",
            engine.path,
            { t: "Depth", c: DEPTH },
            { fen, moves: [], annotateNovelties: false, referenceDb: null, reversed: false },
            uciOptions,
        );
        const best = res.status === "ok" ? res.data[0]?.best[0] : undefined;
        cache.set(fen, {
            score: best?.score.value ?? null,
            line: best?.sanMoves.slice(0, 8) ?? [],
            depth: best?.depth ?? 0,
        });
    } catch {
        cache.set(fen, { score: null, line: [], depth: 0 });
    } finally {
        running = null;
        notify();
        void pump();
    }
}

/** Valutazioni già calcolate e posizione in corso; il componente si aggiorna quando cambiano. */
export function useEngineEvals() {
    useSyncExternalStore(subscribe, () => version);
    return {
        get: (fen: string | null | undefined) => (fen ? cache.get(fen) : undefined),
        running,
    };
}
