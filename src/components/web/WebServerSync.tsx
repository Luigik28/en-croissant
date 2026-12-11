// Fork (sezione web): componente invisibile montato in App.tsx. Accende il server web all'avvio
// se era acceso e passa al server le impostazioni del desktop che servono alla pagina web
// (account, AI, report, piano di studi, scacchiera, motori, cartella dei database).
import { useAtomValue } from "jotai";
import { useEffect } from "react";
import { commands } from "@/bindings";
import { reportSettingsAtom } from "@/components/panels/analysis/ReportModal";
import { coachConfigAtom } from "@/components/panels/coach/coach";
import { studySettingsAtom } from "@/components/study/selection";
import {
  boardImageAtom,
  enginesAtom,
  pieceSetAtom,
  sessionsAtom,
  storedDatabasesDirAtom,
} from "@/state/atoms";
import { getDatabasesDir } from "@/utils/directories";
import { SHARED_KEYS, type SharedState } from "@/web/shared";
import { webSettingsAtom } from "./webSettings";

let autostartDone = false;

export default function WebServerSync() {
  const settings = useAtomValue(webSettingsAtom);
  // Letti solo per sapere quando qualcosa cambia: i valori si prendono dal localStorage.
  const sessions = useAtomValue(sessionsAtom);
  const coach = useAtomValue(coachConfigAtom);
  const report = useAtomValue(reportSettingsAtom);
  const study = useAtomValue(studySettingsAtom);
  const pieceSet = useAtomValue(pieceSetAtom);
  const boardImage = useAtomValue(boardImageAtom);
  const databasesDir = useAtomValue(storedDatabasesDirAtom);
  const engines = useAtomValue(enginesAtom);

  // Accensione all'avvio (una volta sola, anche se la finestra si ricarica).
  useEffect(() => {
    if (autostartDone) return;
    autostartDone = true;
    if (!settings.enabled || settings.password.trim().length < 4) return;
    commands.webStatus().then((status) => {
      if (status.running) return;
      commands.webStart(settings.port, settings.password).then((res) => {
        if (res.status === "error") console.warn("Sezione web:", res.error);
      });
    });
  }, [settings]);

  useEffect(() => {
    // I motori si leggono da un file: si aspetta che siano caricati.
    if (engines === undefined) return;
    let alive = true;
    const storage: Record<string, string> = {};
    for (const key of SHARED_KEYS) {
      const value = localStorage.getItem(key);
      if (value !== null) storage[key] = value;
    }
    getDatabasesDir()
      .catch(() => null)
      .then((dir) => {
        if (!alive) return;
        const state: SharedState = { storage, engines, databasesDir: dir };
        commands.webSetShared(JSON.stringify(state));
      });
    return () => {
      alive = false;
    };
  }, [sessions, coach, report, study, pieceSet, boardImage, databasesDir, engines]);

  return null;
}
