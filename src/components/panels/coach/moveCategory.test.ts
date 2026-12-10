import { parseUci } from "chessops";
import { expect, test } from "vitest";
import { createNode, defaultTree, type TreeNode } from "@/utils/treeReducer";
import { bestArrow, lineFens, sameSan, scoreCategory } from "./moveCategory";

const cp = (value: number) => ({ value: { type: "cp" as const, value }, wdl: null });

/** Nodo minimo: `halfMoves` dispari = ha mosso il Bianco. */
function node(halfMoves: number, score: number | null, san = "e4"): TreeNode {
    const n = createNode({ fen: `fen${halfMoves}`, move: parseUci("e2e4")!, san, halfMoves });
    n.score = score === null ? null : cp(score);
    return n;
}

test("migliore solo se è la prima scelta del motore", () => {
    const parent = node(0, 30);
    expect(scoreCategory(parent, node(1, 25, "e4"), "e4")).toBe("best");
    // Stessa valutazione ma non è la prima scelta: eccellente.
    expect(scoreCategory(parent, node(1, 30, "d4"), "e4")).toBe("excellent");
    // Prima scelta anche se la valutazione dopo la mossa è scesa (rumore del motore).
    expect(scoreCategory(parent, node(1, -40, "Nf3+"), "Nf3")).toBe("best");
    // Senza archivio nessuna mossa è "migliore".
    expect(scoreCategory(parent, node(1, 30, "e4"), null)).toBe("excellent");
});

test("categoria dalla perdita di probabilità di vittoria", () => {
    const parent = node(0, 30);
    expect(scoreCategory(parent, node(1, 35))).toBe("excellent"); // migliora: rumore del motore
    expect(scoreCategory(parent, node(1, 10))).toBe("excellent"); // perde 1,8 punti
    expect(scoreCategory(parent, node(1, -10))).toBe("good"); // perde 3,7 punti
    expect(scoreCategory(parent, node(1, -60))).toBe("?!");
    expect(scoreCategory(parent, node(1, -150))).toBe("?");
    expect(scoreCategory(parent, node(1, -600))).toBe("??");
});

test("le valutazioni sono dal punto di vista del Bianco: per il Nero il segno si inverte", () => {
    const parent = node(1, -30);
    expect(scoreCategory(parent, node(2, -35))).toBe("excellent");
    expect(scoreCategory(parent, node(2, 200))).toBe("??");
});

test("senza valutazioni niente categoria, tranne lo scacco matto", () => {
    expect(scoreCategory(node(0, null), node(1, 20))).toBeNull();
    expect(scoreCategory(node(0, 20), node(1, null))).toBeNull();
    expect(scoreCategory(node(0, 900), node(1, null, "Qh7#"))).toBe("best");
});

test("confronto delle mosse in SAN senza scacco e matto", () => {
    expect(sameSan("Qxf7+", "Qxf7#")).toBe(true);
    expect(sameSan("O-O", "O-O")).toBe(true);
    expect(sameSan("Nbd2", "Nfd2")).toBe(false);
    expect(sameSan(null, "e4")).toBe(false);
});

test("la linea segue il percorso e poi la continuazione principale", () => {
    const root = defaultTree().root;
    const a = node(1, null);
    const b = node(2, null);
    const c = node(2, null);
    const d = node(3, null);
    a.children = [b, c];
    c.children = [d];
    root.children = [a];
    // Variante: radice → a → c (secondo figlio) → d (continuazione).
    expect(lineFens(root, [0, 1])).toEqual([root.fen, a.fen, c.fen, d.fen]);
    // Linea principale dalla radice.
    expect(lineFens(root, [])).toEqual([root.fen, a.fen, b.fen]);
});

test("freccia della mossa migliore", () => {
    const start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    expect(bestArrow(start, "Nf3", "e4")).toEqual({ from: "g1", to: "f3" });
    // Uguale alla mossa giocata (anche con lo scacco), non valida o assente: nessuna freccia.
    expect(bestArrow(start, "e4", "e4")).toBeNull();
    expect(bestArrow(start, "Nf6", "e4")).toBeNull();
    expect(bestArrow(start, null, "e4")).toBeNull();
    // Arrocco: la freccia va sulla casa d'arrivo del re, non sulla torre.
    const castle = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
    expect(bestArrow(castle, "O-O", "Kf1")).toEqual({ from: "e1", to: "g1" });
    expect(bestArrow(castle, "O-O-O", "Kf1")).toEqual({ from: "e1", to: "c1" });
    expect(bestArrow(castle.replace(" w ", " b "), "O-O", "Kf8")).toEqual({ from: "e8", to: "g8" });
});
