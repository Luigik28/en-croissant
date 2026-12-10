// Fork (Coach): colore dell'utente in una partita, dai nomi degli account collegati nella sezione
// Utente (Lichess, Chess.com). Lo usano il Coach e l'apertura delle partite (scacchiera girata
// quando l'utente ha il Nero).

import type { Session } from "./session";
import type { GameHeaders } from "./treeReducer";

/** Colore del giocatore che si allena: quello il cui nome coincide con un account collegato. */
export function userColor(
    headers: Pick<GameHeaders, "white" | "black">,
    sessions: Session[],
): "white" | "black" | null {
    const names = sessions
        .flatMap((s) => [s.lichess?.username, s.chessCom?.username, s.player])
        .filter((n): n is string => !!n)
        .map((n) => n.toLowerCase());
    if (headers.white && names.includes(headers.white.toLowerCase())) return "white";
    if (headers.black && names.includes(headers.black.toLowerCase())) return "black";
    return null;
}

/**
 * Account salvati (lo stesso valore di `sessionsAtom`, che li tiene nel localStorage con la chiave
 * "sessions"). Letti qui direttamente perché `state/atoms` importa `utils/tabs`: importare
 * `sessionsAtom` da `utils/tabs` creerebbe un giro di import.
 */
export function savedSessions(): Session[] {
    try {
        const value = JSON.parse(localStorage.getItem("sessions") ?? "[]");
        return Array.isArray(value) ? value : [];
    } catch {
        return [];
    }
}
