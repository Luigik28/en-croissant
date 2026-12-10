// Categoria di ogni mossa (fork), mostrata come icona sulla scacchiera e nella scheda Coach.
// Non salva niente di nuovo nel PGN: la categoria si ricava al volo da
// - l'elenco delle aperture dell'app (mosse da libro);
// - l'archivio delle analisi di Stockfish (prima scelta del motore, per "Migliore");
// - le valutazioni già presenti nei nodi (quelle salvate come [%eval] nel PGN).
// Le ultime due arrivano dal comando Rust `coachLineInfo`.
// Le annotazioni (! ? ecc.) hanno la precedenza: chi mostra la categoria lo fa solo se mancano.

import { isNormal, kingCastlesTo, makeSquare, type SquareName } from "chessops";
import { parseSan } from "chessops/san";
import { atom, getDefaultStore, useAtomValue } from "jotai";
import { useContext, useEffect, useMemo, useState } from "react";
import { useStore } from "zustand";
import { type CoachLineInfo, commands } from "@/bindings";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import { ANNOTATION_INFO, isBasicAnnotation } from "@/utils/annotation";
import { positionFromFen } from "@/utils/chessops";
import { getWinChance, normalizeScore } from "@/utils/score";
import { getNodeAtPath, type TreeNode } from "@/utils/treeReducer";

/** Le prime quattro sono nuove; "?!", "?" e "??" riusano i simboli delle annotazioni. */
export type MoveCategory = "book" | "best" | "excellent" | "good" | "?!" | "?" | "??";

export type NewCategory = Exclude<MoveCategory, "?!" | "?" | "??">;

/** Colori simili a quelli di Chess.com, così le icone si riconoscono subito. */
export const CATEGORY_INFO: Record<NewCategory, { color: string; translationKey: string }> = {
    book: { color: "#a88865", translationKey: "Coach.Category.Book" },
    best: { color: "#81b64c", translationKey: "Coach.Category.Best" },
    excellent: { color: "#96bc4b", translationKey: "Coach.Category.Excellent" },
    good: { color: "#96af8b", translationKey: "Coach.Category.Good" },
};

export function isNewCategory(c: string): c is NewCategory {
    return c in CATEGORY_INFO;
}

/** Colore e chiave di traduzione del nome: le categorie nuove hanno i loro, ?! ? ?? quelli delle annotazioni. */
export function categoryStyle(c: MoveCategory): { color: string; translationKey: string } {
    if (isNewCategory(c)) return CATEGORY_INFO[c];
    const info = ANNOTATION_INFO[c];
    return { color: info.color ?? "gray", translationKey: `Annotate.${info.translationKey}` };
}

/** Stessa mossa in SAN, ignorando i simboli di scacco e matto. */
export function sameSan(a: string | null | undefined, b: string | null | undefined) {
    const clean = (s: string) => s.replace(/[+#]+$/, "");
    return !!a && !!b && clean(a) === clean(b);
}

/**
 * Categoria di una mossa, come su Chess.com:
 * - "best" se è esattamente la prima scelta di Stockfish (`bestSan`, dall'archivio);
 * - altrimenti in base alla probabilità di vittoria persa da chi muove (0-100, la stessa
 *   formula del report): fino a 2 "excellent", fino a 5 "good", poi ?! ? ?? con le soglie del
 *   report (5, 10, 20).
 * Senza la prima scelta del motore (posizione non nell'archivio) nessuna mossa è "best".
 */
export function scoreCategory(
    parent: TreeNode,
    node: TreeNode,
    bestSan?: string | null,
): MoveCategory | null {
    if (!node.move) return null;
    if (sameSan(bestSan, node.san)) return "best";
    // Stockfish non valuta le posizioni finite: lo scacco matto è comunque la mossa migliore.
    if (!node.score) return node.san?.endsWith("#") ? "best" : null;
    if (!parent.score) return null;
    const color = node.halfMoves % 2 === 1 ? "white" : "black";
    const loss =
        getWinChance(normalizeScore(parent.score.value, color)) -
        getWinChance(normalizeScore(node.score.value, color));
    if (loss > 20) return "??";
    if (loss > 10) return "?";
    if (loss > 5) return "?!";
    if (loss > 2) return "good";
    return "excellent";
}

// ---------------------------------------------------------------------------
// Dati della linea: mosse da libro e prime scelte del motore
// ---------------------------------------------------------------------------

/**
 * FEN della linea che si sta guardando: dalla radice al nodo `path`, poi avanti lungo la
 * continuazione principale. Serve la continuazione perché anche le mosse intermedie senza nome
 * prima di una posizione nota sono teoria; inoltre così la linea resta la stessa mentre si
 * scorrono le mosse e Rust viene interrogato una volta sola.
 */
export function lineFens(root: TreeNode, path: number[]): string[] {
    const fens = [root.fen];
    let node = root;
    for (const i of path) {
        node = node.children[i];
        if (!node) return fens;
        fens.push(node.fen);
    }
    while (node.children.length > 0) {
        node = node.children[0];
        fens.push(node.fen);
    }
    return fens;
}

/** Indice dell'ultima mossa da libro della linea (0 = nessuna). Le mosse 1..indice sono da libro. */
export async function bookIndex(fens: string[]): Promise<number> {
    return (await commands.coachLineInfo(fens)).lastBook;
}

// Cresce quando il Coach aggiorna l'archivio delle analisi: le icone si ricalcolano.
const archiveVersionAtom = atom(0);

export function bumpArchiveVersion() {
    getDefaultStore().set(archiveVersionAtom, (v) => v + 1);
}

/** Dati della linea per un componente React: `undefined` finché la risposta non arriva. */
function useLineInfo(fens: string[], reportInProgress: boolean): CoachLineInfo | undefined {
    const version = useAtomValue(archiveVersionAtom);
    const key = fens.join("|");
    const [state, setState] = useState<{ key: string; info: CoachLineInfo }>();
    // Si richiede di nuovo quando cambia la linea, quando finisce un report (anche avviato dalla
    // scheda Report) e quando il Coach aggiorna l'archivio.
    useEffect(() => {
        if (reportInProgress) return;
        let alive = true;
        commands
            .coachLineInfo(key.split("|"))
            .then((info) => alive && setState({ key, info }))
            .catch(() => {});
        return () => {
            alive = false;
        };
    }, [key, reportInProgress, version]);
    return state?.key === key ? state.info : undefined;
}

/** Freccia della mossa migliore: casa di partenza e di arrivo, come le vuole la scacchiera. */
export type BestArrow = { from: SquareName; to: SquareName };

/** Categoria della mossa selezionata e, se è una mossa sbagliata, la prima scelta di Stockfish. */
export type MoveReview = { category: MoveCategory | null; best: BestArrow | null };

const MISTAKES: readonly string[] = ["?!", "?", "??"];

/**
 * Mossa sbagliata: ?!, ? o ?? tra le annotazioni o, se non ce ne sono (come sulla scacchiera,
 * le annotazioni hanno la precedenza), nella categoria ricavata dalle valutazioni.
 */
function isMistake(node: TreeNode, category: MoveCategory | null): boolean {
    const annotation = node.annotations.find((a) => isBasicAnnotation(a));
    return MISTAKES.includes(annotation ?? category ?? "");
}

/** Case della mossa `san` nella posizione `fen` (null se non è valida o è quella giocata). */
export function bestArrow(
    fen: string,
    san: string | null | undefined,
    played: string | null | undefined,
): BestArrow | null {
    if (!san || sameSan(san, played)) return null;
    const [pos] = positionFromFen(fen);
    if (!pos) return null;
    const move = parseSan(pos, san);
    if (!move || !isNormal(move)) return null;
    let to = move.to;
    // chessops scrive l'arrocco come re che va sulla propria torre: la freccia va sulla casa
    // d'arrivo del re (colonna g o c).
    if (pos.board.get(move.from)?.role === "king" && pos.board.get(move.to)?.color === pos.turn) {
        to = kingCastlesTo(pos.turn, move.to > move.from ? "h" : "a");
    }
    return { from: makeSquare(move.from), to: makeSquare(to) };
}

/** Categoria della mossa selezionata e mossa migliore se è sbagliata (una sola richiesta a Rust). */
export function useMoveReview(): MoveReview {
    const store = useContext(TreeStateContext)!;
    const root = useStore(store, (s) => s.root);
    const position = useStore(store, (s) => s.position);
    const reportInProgress = useStore(store, (s) => s.report.inProgress);
    const fens = useMemo(() => lineFens(root, position), [root, position]);
    const info = useLineInfo(fens, reportInProgress);

    const none = { category: null, best: null };
    const node = getNodeAtPath(root, position);
    if (position.length === 0 || !node.move) return none;
    // Aspetta la risposta, così l'icona non cambia subito dopo.
    if (!info) return none;
    const parent = getNodeAtPath(root, position.slice(0, -1));
    const bestSan = info.bestSan[position.length - 1];
    const category =
        position.length <= info.lastBook ? "book" : scoreCategory(parent, node, bestSan);
    const best = isMistake(node, category) ? bestArrow(parent.fen, bestSan, node.san) : null;
    return { category, best };
}

/** Categoria della mossa selezionata nella scheda corrente (null se non c'è niente da mostrare). */
export function useMoveCategory(): MoveCategory | null {
    return useMoveReview().category;
}
