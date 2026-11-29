// Logica del Coach (fork), separata dall'interfaccia.
// Flusso: analisi di Stockfish, la stessa del report (comando `analyzeGame` con le impostazioni
// del report; Rust ne conserva le linee nell'archivio delle analisi) → giudizio della mossa
// (annotazioni del report) → comando Rust `coachExplainMove` (fatti + prompt + LM Studio) →
// spiegazione salvata come commento della mossa nel PGN.
// Se la partita è già analizzata (report fatto prima) il Coach non rilancia Stockfish: prende le
// linee dall'archivio e analizza solo le posizioni che mancano.

import { isNormal } from "chessops";
import type { TFunction } from "i18next";
import { produce } from "immer";
import { atom, getDefaultStore } from "jotai";
import { atomFamily, atomWithStorage } from "jotai/utils";
import {
    type BestMoves,
    type CoachError,
    type CoachGameInfo,
    type CoachLine,
    type CoachMoveRequest,
    type CoachSettings,
    commands,
    type GoMode,
    type ScoreValue,
} from "@/bindings";
import { reportSettingsAtom } from "@/components/panels/analysis/ReportModal";
import type { TreeStore } from "@/state/store/tree";
import { type Annotation, isBasicAnnotation } from "@/utils/annotation";
import { getVariationLine } from "@/utils/chess";
import { positionFromFen } from "@/utils/chessops";
import type { Engine, LocalEngine } from "@/utils/engines";
import { getAnnotation } from "@/utils/score";
import type { Session } from "@/utils/session";
import { type GameHeaders, getNodeAtPath, type TreeNode } from "@/utils/treeReducer";
import { bookIndex, bumpArchiveVersion, lineFens, scoreCategory } from "./moveCategory";

// ---------------------------------------------------------------------------
// Impostazioni (salvate nel localStorage dell'app). Motore e tempo sono quelli del report.
// ---------------------------------------------------------------------------

export type CoachConfig = {
    url: string;
    model: string;
    level: "beginner" | "advanced";
};

export const coachConfigAtom = atomWithStorage<CoachConfig>("coach-settings", {
    url: "http://localhost:1234/v1",
    model: "google/gemma-4-12b-qat",
    level: "beginner",
});

export function llmSettings(config: CoachConfig): CoachSettings {
    // temperature bassa: il modello deve attenersi ai fatti forniti.
    return { url: config.url, model: config.model, temperature: 0.3, maxTokens: 400 };
}

/** Il motore scelto nelle impostazioni del report, o il primo motore locale. */
export function pickEngine(engines: Engine[] | undefined, id: string): LocalEngine | undefined {
    const local = (engines ?? []).filter((e): e is LocalEngine => e.type === "local");
    return local.find((e) => e.id === id) ?? local[0];
}

// ---------------------------------------------------------------------------
// Stato dell'analisi della partita intera, una per scheda (sopravvive al cambio di pannello)
// ---------------------------------------------------------------------------

export type KeyMove = {
    path: number[];
    label: string;
    annotation: Annotation | "";
    text?: string;
    error?: string;
};

export type CoachJob = {
    running: boolean;
    phase: "engine" | "explain" | "done" | "cancelled" | "error";
    done: number;
    total: number;
    keyMoves: KeyMove[];
    error?: string;
    coachError?: CoachError;
};

export const coachJobFamily = atomFamily((_tab: string) => atom<CoachJob | null>(null));

// Richieste di annullamento, per scheda. Fuori da React: il ciclo continua anche se il pannello
// viene chiuso, e il bottone Annulla deve raggiungerlo anche dopo che il pannello è stato riaperto.
const cancelFlags = new Map<string, boolean>();

export function cancelJob(tab: string) {
    cancelFlags.set(tab, true);
    // Ferma sia il report avviato dal Coach sia le analisi delle singole posizioni.
    return Promise.all([
        commands.cancelAnalysis(`report_${tab}`),
        commands.cancelAnalysis(`coach_${tab}`),
    ]);
}

export function resetCancel(tab: string) {
    cancelFlags.set(tab, false);
}

export function isCancelled(tab: string) {
    return cancelFlags.get(tab) === true;
}

// ---------------------------------------------------------------------------
// Commento nel PGN: la spiegazione è una riga che inizia con "Coach: "
// ---------------------------------------------------------------------------

const COACH_PREFIX = "Coach: ";

export function getCoachText(comment: string | undefined): string | null {
    const line = (comment ?? "").split("\n").find((l) => l.startsWith(COACH_PREFIX));
    return line ? line.slice(COACH_PREFIX.length) : null;
}

/** Sostituisce (o aggiunge) la spiegazione del Coach lasciando intatto il resto del commento. */
function withCoachText(comment: string, text: string): string {
    const rest = comment
        .split("\n")
        .filter((l) => !l.startsWith(COACH_PREFIX))
        .join("\n")
        .trim();
    return rest ? `${rest}\n\n${COACH_PREFIX}${text}` : `${COACH_PREFIX}${text}`;
}

// ---------------------------------------------------------------------------
// Conversioni verso i tipi del comando Rust
// ---------------------------------------------------------------------------

function toLine(best: BestMoves): CoachLine {
    const v: ScoreValue = best.score.value;
    return {
        uciMoves: best.uciMoves,
        score: v.type === "mate" ? { cp: null, mate: v.value } : { cp: v.value, mate: null },
    };
}

/** Colore del giocatore che si allena: quello il cui nome coincide con un account collegato. */
export function userColor(headers: GameHeaders, sessions: Session[]): "white" | "black" | null {
    const names = sessions
        .flatMap((s) => [s.lichess?.username, s.chessCom?.username, s.player])
        .filter((n): n is string => !!n)
        .map((n) => n.toLowerCase());
    if (headers.white && names.includes(headers.white.toLowerCase())) return "white";
    if (headers.black && names.includes(headers.black.toLowerCase())) return "black";
    return null;
}

async function gameInfo(
    headers: GameHeaders,
    fens: string[],
    user: "white" | "black" | null,
): Promise<CoachGameInfo> {
    // Nome dell'apertura dal database di aperture dell'app (posizione più profonda riconosciuta).
    const opening = await commands.getOpeningFromFens(fens);
    return {
        white: headers.white || null,
        black: headers.black || null,
        whiteElo: headers.white_elo ?? null,
        blackElo: headers.black_elo ?? null,
        opening: opening.status === "ok" ? opening.data : null,
        eco: headers.eco ?? null,
        userColor: user,
    };
}

/** Messaggio leggibile per un errore del Coach; `t` è la funzione di traduzione. */
export function coachErrorMessage(e: CoachError, t: TFunction): string {
    switch (e.kind) {
        case "Unreachable":
            return t("Coach.Error.Unreachable", { url: e.detail });
        case "Timeout":
            return t("Coach.Error.Timeout");
        case "Server":
            return t("Coach.Error.Server", { detail: e.detail });
        case "BadResponse":
            return t("Coach.Error.BadResponse", { detail: e.detail });
        case "InvalidInput":
            return t("Coach.Error.InvalidInput", { detail: e.detail });
        default:
            return String(e);
    }
}

class CoachFailure extends Error {
    constructor(public coachError: CoachError) {
        super(coachError.kind);
    }
}

export function failureMessage(e: unknown, t: TFunction): string {
    if (e instanceof CoachFailure) return coachErrorMessage(e.coachError, t);
    return String(e);
}

// ---------------------------------------------------------------------------
// Stockfish e archivio delle analisi
// ---------------------------------------------------------------------------

type MoveAnalysis = { best: BestMoves[]; novelty: boolean; is_sacrifice: boolean };

/** Analisi di Stockfish, una per posizione; Rust la conserva anche nell'archivio. */
async function analyze(
    tab: string,
    engine: LocalEngine,
    goMode: GoMode,
    fen: string,
    moves: string[],
): Promise<MoveAnalysis[]> {
    const uciOptions = (engine.settings ?? []).map((s) => ({
        ...s,
        value: s.value?.toString() ?? "",
    }));
    const res = await commands.analyzeGame(
        `coach_${tab}`,
        engine.path,
        goMode,
        { annotateNovelties: false, fen, referenceDb: null, reversed: false, moves },
        uciOptions,
    );
    if (res.status === "error") throw new Error(String(res.error));
    bumpArchiveVersion();
    return res.data as MoveAnalysis[];
}

/** Analisi archiviate delle posizioni (null se una posizione non è mai stata analizzata). */
async function archived(fens: string[]): Promise<(MoveAnalysis | null)[]> {
    const rows = await commands.coachCachedAnalysis(fens);
    return rows.map((r) =>
        r
            ? {
                  best: JSON.parse(r.lines) as BestMoves[],
                  novelty: false,
                  is_sacrifice: r.isSacrifice,
              }
            : null,
    );
}

/** Posizione finita (matto o patta): Stockfish non la analizza. */
function isEnd(fen: string) {
    const [pos] = positionFromFen(fen);
    return pos?.isEnd() ?? false;
}

/** Nodi della linea principale, radice compresa. */
function mainline(root: TreeNode): TreeNode[] {
    const nodes = [root];
    while (nodes[nodes.length - 1].children.length > 0) {
        nodes.push(nodes[nodes.length - 1].children[0]);
    }
    return nodes;
}

/**
 * Serve il report prima delle spiegazioni? No se la partita ha già le valutazioni (report fatto,
 * anche in una sessione precedente) oppure se tutte le sue posizioni sono nell'archivio.
 */
export async function needsReport(store: TreeStore): Promise<boolean> {
    const open = mainline(store.getState().root).filter((n) => !isEnd(n.fen));
    if (open.every((n) => n.score)) return false;
    const cached = await archived(open.map((n) => n.fen));
    return cached.some((c) => !c);
}

/** Giudizio della mossa con le stesse soglie del report (?? ? ?! ! !! !?). */
function judge(
    prevprev: MoveAnalysis | null | undefined,
    before: MoveAnalysis,
    after: MoveAnalysis | null | undefined,
    node: TreeNode,
): Annotation | "" {
    if (!after || after.best.length === 0 || before.best.length === 0) return "";
    const color = node.halfMoves % 2 === 1 ? "white" : "black";
    return getAnnotation(
        prevprev?.best[0]?.score.value ?? null,
        before.best[0].score.value,
        after.best[0].score.value,
        color,
        before.best,
        after.is_sacrifice,
        node.san ?? "",
    );
}

// ---------------------------------------------------------------------------
// Spiegazione
// ---------------------------------------------------------------------------

export type ExplainContext = {
    store: TreeStore;
    config: CoachConfig;
    headers: GameHeaders;
    user: "white" | "black" | null;
    tab: string;
    engine: LocalEngine;
    goMode: GoMode;
};

/** FEN dalla radice fino al nodo indicato (compreso), per riconoscere l'apertura. */
function fensAlong(root: TreeNode, path: number[]): string[] {
    const fens = [root.fen];
    let node = root;
    for (const i of path) {
        node = node.children[i];
        if (!node) break;
        fens.push(node.fen);
    }
    return fens;
}

async function requestExplanation(
    ctx: ExplainContext,
    path: number[],
    moveUci: string,
    before: MoveAnalysis,
    after: MoveAnalysis | null | undefined,
    annotation: Annotation | "",
    book: boolean,
) {
    const root = ctx.store.getState().root;
    const node = getNodeAtPath(root, path);
    const parent = getNodeAtPath(root, path.slice(0, -1));
    const request: CoachMoveRequest = {
        fen: parent.fen,
        moveUci,
        bestLines: before.best.map(toLine),
        replyLine: after?.best[0] ? toLine(after.best[0]) : null,
        annotation,
        book,
        clockSeconds: node.clock ?? null,
        game: await gameInfo(ctx.headers, fensAlong(root, path), ctx.user),
        level: ctx.config.level,
    };
    const res = await commands.coachExplainMove(request, llmSettings(ctx.config));
    if (res.status === "error") throw new CoachFailure(res.error);
    return res.data;
}

/** Scrive la spiegazione nel commento della mossa (e valutazione/simbolo se mancano). */
function saveExplanation(
    store: TreeStore,
    path: number[],
    text: string,
    after: MoveAnalysis | null | undefined,
    annotation: Annotation | "",
) {
    store.setState(
        produce((state) => {
            const node = getNodeAtPath(state.root, path);
            if (!node) return;
            node.comment = withCoachText(node.comment ?? "", text);
            if (!node.score && after?.best[0]) node.score = after.best[0].score;
            if (annotation && !node.annotations.some((a: Annotation) => isBasicAnnotation(a))) {
                node.annotations = [...node.annotations, annotation];
            }
            state.dirty = true;
        }),
    );
}

/** Giudizio già presente sulla mossa: annotazione del report (o messa a mano). */
function existingAnnotation(node: TreeNode): Annotation | undefined {
    return node.annotations.find((a) => isBasicAnnotation(a));
}

/** Spiega la mossa che porta al nodo `path`. Usa l'archivio, Stockfish solo se manca. */
export async function explainMove(ctx: ExplainContext, path: number[]) {
    const root = ctx.store.getState().root;
    const node = getNodeAtPath(root, path);
    const moves = getVariationLine(root, path);
    if (!node.move || moves.length === 0) throw new Error("no move");
    // Posizioni: (nonno,) genitore e nodo. Il nonno serve al giudizio "!" come nel report.
    const back = path.length >= 2 ? 2 : 1;
    const fens: string[] = [];
    for (let k = back; k >= 0; k--) {
        fens.push(getNodeAtPath(root, path.slice(0, path.length - k)).fen);
    }
    let analysis: (MoveAnalysis | null)[] = await archived(fens);
    const missing = analysis.some((a, k) => !a && !(k === fens.length - 1 && isEnd(node.fen)));
    if (missing) {
        analysis = await analyze(ctx.tab, ctx.engine, ctx.goMode, fens[0], moves.slice(-back));
    }
    const before = analysis[back - 1];
    const after = analysis[back];
    const prevprev = back === 2 ? analysis[0] : undefined;
    if (!before || before.best.length === 0) throw new Error("engine");
    // Le mosse da libro non ricevono un giudizio: sono teoria, il prompt lo dice a Gemma.
    const book = path.length <= (await bookIndex(lineFens(root, path)));
    const annotation = book
        ? ""
        : (existingAnnotation(node) ?? judge(prevprev, before, after, node));
    const result = await requestExplanation(
        ctx,
        path,
        moves[moves.length - 1],
        before,
        after,
        annotation,
        book,
    );
    saveExplanation(ctx.store, path, result.text, after, annotation);
    return { ...result, annotation };
}

/** Una cattura che riprende subito il pezzo appena catturato: "!" ovvio, non serve spiegarlo. */
function isRecapture(prev: TreeNode, node: TreeNode) {
    return (
        !!prev.move &&
        !!node.move &&
        isNormal(prev.move) &&
        isNormal(node.move) &&
        !!prev.san?.includes("x") &&
        !!node.san?.includes("x") &&
        prev.move.to === node.move.to
    );
}

const KEY_ANNOTATIONS: (Annotation | "")[] = ["??", "?", "?!", "!", "!!", "!?"];

/**
 * Spiega le mosse importanti della linea principale (errori, imprecisioni, mosse buone; non le
 * mosse da libro). Va chiamata quando la partita è già analizzata: dopo il report, oppure con
 * tutte le posizioni nell'archivio (vedi `needsReport`). Aggiorna `coachJobFamily(tab)` man mano.
 */
export async function explainGame(ctx: ExplainContext) {
    const jobAtom = coachJobFamily(ctx.tab);
    const setJob = (job: CoachJob) => getDefaultStore().set(jobAtom, job);
    const cancelled = () => isCancelled(ctx.tab);
    let job: CoachJob = { running: true, phase: "explain", done: 0, total: 0, keyMoves: [] };
    setJob(job);

    let nodes = mainline(ctx.store.getState().root);
    const cached = await archived(nodes.map((n) => n.fen));

    // Analisi nell'archivio ma non nella partita (per esempio riaperta senza salvare): la si
    // applica come fa il report, così anche la scheda Report è completa. Senza Stockfish.
    const open = nodes.map((n, i) => ({ n, i })).filter(({ n }) => !isEnd(n.fen));
    if (open.some(({ n }) => !n.score) && open.every(({ i }) => cached[i])) {
        const { variations } = getDefaultStore().get(reportSettingsAtom);
        ctx.store.getState().addAnalysis(
            open.map(({ i }) => cached[i]!),
            { showVariations: variations },
        );
        nodes = mainline(ctx.store.getState().root);
    }

    // Mosse da spiegare, escluse quelle da libro (le prime `lastBook`). Il giudizio è quello del
    // report; per le partite con le sole valutazioni (per esempio da Lichess) si ricava da quelle.
    const mainPath: number[] = Array(nodes.length - 1).fill(0);
    const moves = getVariationLine(nodes[0], mainPath);
    const lastBook = await bookIndex(lineFens(nodes[0], mainPath));
    const keys: { index: number; annotation: Annotation | "" }[] = [];
    for (let i = lastBook + 1; i < nodes.length; i++) {
        const fromScores = scoreCategory(nodes[i - 1], nodes[i]);
        const annotation =
            existingAnnotation(nodes[i]) ??
            (fromScores === "?!" || fromScores === "?" || fromScores === "??" ? fromScores : "");
        if (!KEY_ANNOTATIONS.includes(annotation)) continue;
        if (annotation === "!" && isRecapture(nodes[i - 1], nodes[i])) continue;
        keys.push({ index: i, annotation });
    }
    const label = (i: number) => {
        const n = nodes[i];
        const num = Math.ceil(n.halfMoves / 2);
        return `${num}${n.halfMoves % 2 === 1 ? "." : "..."} ${n.san}`;
    };
    job = {
        ...job,
        total: keys.length,
        keyMoves: keys.map((k) => ({
            path: Array(k.index).fill(0),
            label: label(k.index),
            annotation: k.annotation,
        })),
    };
    setJob(job);

    for (let k = 0; k < keys.length; k++) {
        if (cancelled()) {
            setJob({ ...job, running: false, phase: "cancelled" });
            return;
        }
        const { index, annotation } = keys[k];
        const path = Array(index).fill(0);
        try {
            let before = cached[index - 1];
            let after = cached[index];
            // Linee mancanti nell'archivio (analisi fatta prima che esistesse): solo questa mossa.
            if (!before || (!after && !isEnd(nodes[index].fen))) {
                const res = await analyze(ctx.tab, ctx.engine, ctx.goMode, nodes[index - 1].fen, [
                    moves[index - 1],
                ]);
                before = res[0] ?? null;
                after = res[1] ?? null;
            }
            if (!before) throw new Error("engine");
            const result = await requestExplanation(
                ctx,
                path,
                moves[index - 1],
                before,
                after,
                annotation,
                false,
            );
            saveExplanation(ctx.store, path, result.text, after, annotation);
            job = {
                ...job,
                done: k + 1,
                keyMoves: job.keyMoves.map((m, j) => (j === k ? { ...m, text: result.text } : m)),
            };
            setJob(job);
        } catch (e) {
            if (cancelled()) {
                setJob({ ...job, running: false, phase: "cancelled" });
                return;
            }
            // Se il server non risponde è inutile continuare con le altre mosse.
            if (
                e instanceof CoachFailure &&
                ["Unreachable", "Timeout"].includes(e.coachError.kind)
            ) {
                setJob({ ...job, running: false, phase: "error", coachError: e.coachError });
                return;
            }
            job = {
                ...job,
                done: k + 1,
                keyMoves: job.keyMoves.map((m, j) =>
                    j === k
                        ? { ...m, error: e instanceof CoachFailure ? e.coachError.kind : String(e) }
                        : m,
                ),
            };
            setJob(job);
        }
    }
    setJob({ ...job, running: false, phase: "done" });
}
