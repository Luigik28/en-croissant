import type { DrawShape } from "@lichess-org/chessground/draw";
import { Box } from "@mantine/core";
import { type NormalMove, parseSquare } from "chessops";
import { chessgroundDests } from "chessops/compat";
import { Chessground } from "@/chessground/Chessground";
import { positionFromFen } from "@/utils/chessops";

// Esercizio (fork): scacchiera della posizione prima dell'errore. Il giocatore muove un pezzo
// (la promozione è sempre a donna); dopo la risposta la scacchiera non si muove più e mostra le
// frecce della mossa migliore e di quella giocata.
export default function ExerciseBoard({
  fen,
  orientation,
  interactive,
  shapes,
  onMove,
}: {
  fen: string;
  orientation: "white" | "black";
  interactive: boolean;
  shapes: DrawShape[];
  onMove: (move: NormalMove) => void;
}) {
  const [pos] = positionFromFen(fen);
  const turn = pos?.turn ?? "white";
  const dests = pos && interactive ? chessgroundDests(pos) : new Map();
  return (
    <Box w="100%" maw={460}>
      <Chessground
        fen={fen}
        orientation={orientation}
        turnColor={turn}
        coordinates
        check={pos?.isCheck()}
        animation={{ enabled: true }}
        movable={{
          free: false,
          color: interactive ? turn : undefined,
          dests,
          showDests: true,
          events: {
            after: (orig, dest) => {
              const from = parseSquare(orig);
              const to = parseSquare(dest);
              if (from === undefined || to === undefined || !pos) return;
              const promotion =
                pos.board.get(from)?.role === "pawn" && (dest[1] === "8" || dest[1] === "1");
              onMove({ from, to, promotion: promotion ? "queen" : undefined });
            },
          },
        }}
        drawable={{ enabled: true, visible: true, autoShapes: shapes }}
      />
    </Box>
  );
}
