import Board from "@/components/boards/Board";
import { TreeStateContext } from "@/components/common/TreeStateContext";
import type { LearnSession } from "./learn";
import { useLearnState } from "./LearnPanel";

// «Impara dai tuoi errori» (fork): la scacchiera del desktop durante l'esercizio. È la stessa
// scacchiera dell'analisi, ma legge la copia della partita della sessione (le mosse provate non
// toccano la partita) e si muove solo quando si aspetta un tentativo.
export default function LearnBoard({
  session,
  boardRef,
}: {
  session: LearnSession;
  boardRef: React.MutableRefObject<HTMLDivElement | null>;
}) {
  const state = useLearnState(session);
  return (
    <TreeStateContext.Provider value={session.store}>
      <Board
        learning
        editingMode={false}
        boardRef={boardRef}
        movable={state.phase === "solve" ? "turn" : "none"}
        onMove={() => void session.attempted()}
      />
    </TreeStateContext.Provider>
  );
}
