// Fork (sezione web): scacchiera della partita aperta. Mostra come sul desktop l'ultima mossa, il
// simbolo o la categoria della mossa e, sulle mosse sbagliate, la freccia verde con la prima
// scelta di Stockfish. I pezzi si spostano (solo mosse legali): GameView decide cosa farne.
import type { DrawBrushes, DrawShape } from "@lichess-org/chessground/draw";
import type { Key } from "@lichess-org/chessground/types";
import { Box } from "@mantine/core";
import { isNormal, makeSquare, type NormalMove, parseSquare } from "chessops";
import { chessgroundDests } from "chessops/compat";
import { useContext } from "react";
import { useStore } from "zustand";
import AnnotationHint from "@/components/boards/AnnotationHint";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import MoveCategoryHint from "@/components/panels/coach/MoveCategoryHint";
import { CATEGORY_INFO, type MoveReview } from "@/components/panels/coach/moveCategory";
import { Chessground } from "@/chessground/Chessground";
import { getMoveDestination } from "@/utils/chess";
import { positionFromFen } from "@/utils/chessops";

const BRUSHES = {
  coachBest: { key: "cb", color: CATEGORY_INFO.best.color, opacity: 0.85, lineWidth: 10 },
} as unknown as DrawBrushes;

export default function WebBoard({
  orientation,
  review,
  onMove,
  movable = true,
}: {
  orientation: "white" | "black";
  /** Categoria della mossa e freccia (calcolate una volta da GameView). */
  review: MoveReview;
  /** Mossa fatta spostando un pezzo. */
  onMove: (move: NormalMove) => void;
  /** Falso mentre «Impara dai tuoi errori» giudica un tentativo. */
  movable?: boolean;
}) {
  const store = useContext(TreeStateContext)!;
  const node = useStore(store, (s) => s.currentNode());
  const [pos] = positionFromFen(node.fen);

  const lastMove =
    node.move && isNormal(node.move)
      ? ([makeSquare(node.move.from), makeSquare(node.move.to)] as Key[])
      : undefined;
  // Frecce del nodo (quelle di «Impara dai tuoi errori» o disegnate nel PGN) e mossa migliore.
  const shapes: DrawShape[] = [
    ...node.shapes,
    ...(review.best
      ? [{ orig: review.best.from, dest: review.best.to, brush: "coachBest" } as DrawShape]
      : []),
  ];
  const square = getMoveDestination(node);
  // Come sul desktop: la "N" (novità) da sola lascia il posto alla categoria, colorata.
  const annotation = node.annotations.find((a) => a !== "N");

  return (
    <Box pos="relative" w="100%">
      <Chessground
        fen={node.fen}
        orientation={orientation}
        turnColor={pos?.turn}
        coordinates
        movable={{
          free: false,
          color: movable ? pos?.turn : undefined,
          dests: pos && movable ? chessgroundDests(pos) : new Map(),
          showDests: true,
          events: {
            after(orig, dest) {
              const from = parseSquare(orig);
              const to = parseSquare(dest);
              if (from === undefined || to === undefined || !pos) return;
              // Promozione: donna, come l'impostazione predefinita del desktop.
              const promotes =
                pos.board.get(from)?.role === "pawn" && (dest[1] === "8" || dest[1] === "1");
              onMove({ from, to, ...(promotes ? { promotion: "queen" as const } : {}) });
            },
          },
        }}
        premovable={{ enabled: false }}
        lastMove={lastMove}
        check={pos?.isCheck() ? pos.turn : false}
        drawable={{ enabled: false, visible: true, autoShapes: shapes, brushes: BRUSHES }}
      />
      {node.move && square !== undefined && (
        <Box pos="absolute" top={0} left={0} w="100%" h="100%" style={{ pointerEvents: "none" }}>
          {annotation ? (
            <Box pos="relative" w="100%" h="100%">
              <AnnotationHint orientation={orientation} square={square} annotation={annotation} />
            </Box>
          ) : (
            <MoveCategoryHint
              orientation={orientation}
              square={square}
              category={review.category}
              novelty={node.annotations.includes("N")}
              offset="0"
            />
          )}
        </Box>
      )}
    </Box>
  );
}
