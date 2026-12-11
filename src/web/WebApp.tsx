// Fork (sezione web): interfaccia per telefono e PC. Due schermate: le partite dell'utente
// (aggiornamento dei database e analisi in blocco) e la partita aperta (scacchiera, mosse,
// spiegazioni del Coach). Il pulsante "indietro" del browser torna all'elenco.
import "@mantine/core/styles.css";
import "@/styles/chessgroundBaseOverride.css";
import "@/styles/chessgroundColorsOverride.css";
import "@/styles/global.css";

import { createTheme, MantineProvider } from "@mantine/core";
import dayjs from "dayjs";
import customParseFormat from "dayjs/plugin/customParseFormat";
import i18n from "i18next";
import LanguageDetector from "i18next-browser-languagedetector";
import { setAutoFreeze } from "immer";
import { useAtomValue } from "jotai";
import { useCallback, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { initReactI18next } from "react-i18next";
import type { NormalizedGame } from "@/bindings";
import { reportSettingsAtom } from "@/components/panels/analysis/ReportModal";
import { coachConfigAtom } from "@/components/panels/coach/coach";
import { pieceSetAtom, sessionsAtom } from "@/state/atoms";
import en_US from "@/translation/en-US.json";
import it_IT from "@/translation/it-IT.json";
import type { AccountSource } from "./data";
import GameView from "./GameView";
import GamesHome from "./GamesHome";
import type { SharedState } from "./shared";

export type OpenGame = { source: AccountSource; game: NormalizedGame };

const theme = createTheme({ primaryColor: "blue" });

function WebApp({ shared }: { shared: SharedState }) {
  const pieceSet = useAtomValue(pieceSetAtom);
  // Atomi letti anche fuori da React (il Coach legge le impostazioni del report con lo store di
  // jotai): montati qui, così hanno i valori copiati dal desktop.
  useAtomValue(reportSettingsAtom);
  useAtomValue(coachConfigAtom);
  useAtomValue(sessionsAtom);

  const [open, setOpen] = useState<OpenGame | null>(null);

  // Partita aperta = una voce nella cronologia: "indietro" (anche il gesto del telefono) torna
  // all'elenco invece di uscire dalla pagina.
  const openGame = useCallback((game: OpenGame) => {
    window.history.pushState({ game: game.game.id }, "");
    setOpen(game);
    window.scrollTo(0, 0);
  }, []);
  useEffect(() => {
    const onPop = () => setOpen(null);
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);

  return (
    <MantineProvider theme={theme} defaultColorScheme="dark" forceColorScheme="dark">
      <link rel="stylesheet" href={`/pieces/${pieceSet}.css`} />
      {open ? (
        <GameView
          key={`${open.source.file}:${open.game.id}`}
          open={open}
          shared={shared}
          onBack={() => window.history.back()}
        />
      ) : (
        <GamesHome shared={shared} onOpen={openGame} />
      )}
    </MantineProvider>
  );
}

export function renderWebApp(shared: SharedState) {
  i18n
    .use(LanguageDetector)
    .use(initReactI18next)
    .init({
      resources: { "en-US": en_US, "it-IT": it_IT },
      detection: { order: ["localStorage"], caches: [] },
      fallbackLng: "en-US",
      returnEmptyString: false,
      // React protegge già il testo: così indirizzi e messaggi d'errore restano leggibili.
      interpolation: { escapeValue: false },
    });
  dayjs.extend(customParseFormat);
  setAutoFreeze(false);
  createRoot(document.getElementById("app")!).render(<WebApp shared={shared} />);
}
