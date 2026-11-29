import {
  Autocomplete,
  Button,
  Group,
  SegmentedControl,
  Stack,
  Text,
  TextInput,
} from "@mantine/core";
import { useAtom } from "jotai";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { coachConfigAtom, coachErrorMessage } from "./coach";

// Impostazioni del Coach (fork): server LLM, modello e livello. Salvate in localStorage.
// Motore e tempo di Stockfish sono quelli del report (si scelgono nella sua finestra).
function CoachSettings() {
  const { t } = useTranslation();
  const [config, setConfig] = useAtom(coachConfigAtom);
  const [models, setModels] = useState<string[]>([]);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);

  // Interroga il server (GET /models): verifica che sia acceso e riempie la lista dei modelli.
  async function checkServer() {
    setStatus(null);
    const res = await commands.coachListModels(config.url);
    if (res.status === "ok") {
      setModels(res.data);
      setStatus({ ok: true, text: t("Coach.Settings.Connected", { n: res.data.length }) });
    } else {
      setStatus({ ok: false, text: coachErrorMessage(res.error, t) });
    }
  }

  return (
    <Stack gap="xs">
      <TextInput
        size="xs"
        label={t("Coach.Settings.Url")}
        value={config.url}
        onChange={(e) => setConfig({ ...config, url: e.currentTarget.value })}
      />
      <Autocomplete
        size="xs"
        label={t("Coach.Settings.Model")}
        data={models}
        value={config.model}
        onChange={(model) => setConfig({ ...config, model })}
      />
      <Group gap="xs">
        <Button size="xs" variant="default" onClick={checkServer}>
          {t("Coach.Settings.Check")}
        </Button>
        {status && (
          <Text size="xs" c={status.ok ? "teal" : "red"}>
            {status.text}
          </Text>
        )}
      </Group>
      <Text size="xs" fw={500}>
        {t("Coach.Settings.Level")}
      </Text>
      <SegmentedControl
        size="xs"
        value={config.level}
        onChange={(v) => setConfig({ ...config, level: v as "beginner" | "advanced" })}
        data={[
          { value: "beginner", label: t("Coach.Settings.Beginner") },
          { value: "advanced", label: t("Coach.Settings.Advanced") },
        ]}
      />
    </Stack>
  );
}

export default CoachSettings;
