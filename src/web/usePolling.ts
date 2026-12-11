// Fork (sezione web): legge un valore a intervalli finché `active` è vero (la pagina web non
// riceve gli eventi dell'app, per esempio l'avanzamento di download e analisi).
import { useEffect, useState } from "react";

export function usePolling<T>(read: () => Promise<T>, active: boolean, ms: number): T | null {
    const [value, setValue] = useState<T | null>(null);
    useEffect(() => {
        if (!active) {
            setValue(null);
            return;
        }
        let alive = true;
        const tick = () =>
            read()
                .then((v) => alive && setValue(v))
                .catch(() => {});
        tick();
        const id = setInterval(tick, ms);
        return () => {
            alive = false;
            clearInterval(id);
        };
        // `read` cambia a ogni render: conta solo quando parte e si ferma.
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [active, ms]);
    return value;
}
