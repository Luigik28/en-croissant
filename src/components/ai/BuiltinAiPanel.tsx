import { Badge, Button, Group, Progress, Stack, Text } from "@mantine/core";
import { IconDownload, IconTrash } from "@tabler/icons-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type LocalAiStatus } from "@/bindings";
import { useProgress } from "@/hooks/useProgress";

// AI integrata (fork), nelle impostazioni della pagina "Intelligenza artificiale": al posto di
// indirizzo e chiave mostra se modello e programma sono scaricati, quanto occupano e se il
// server è acceso, con i pulsanti Scarica (barra di avanzamento, Annulla) ed Elimina.
// Il server lo avvia e lo chiude il backend Rust: qui non serve altro.
export default function BuiltinAiPanel({
  model,
  onModel,
}: {
  /** Modello salvato nella scheda. */
  model: string;
  onModel: (model: string) => void;
}) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<LocalAiStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Stessi eventi di avanzamento dello scaricamento dei motori.
  const progress = useProgress("local_ai_download");

  async function refresh() {
    const res = await commands.localAiStatus();
    if (res.status === "ok") {
      setStatus(res.data);
      // Il nome del modello (mostrato nella scheda) è quello scaricato.
      const installed = res.data.installed ? res.data.model : "";
      if (installed !== model) onModel(installed);
    } else {
      setError(res.error);
    }
  }

  // La pagina ricrea questo pannello a ogni cambio di scheda: lo stato si legge all'apertura e
  // dopo ogni scaricamento o eliminazione.
  useEffect(() => {
    refresh();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- solo all'apertura del pannello
  }, []);

  async function download() {
    setError(null);
    setBusy(true);
    const res = await commands.localAiDownload();
    setBusy(false);
    progress.clear();
    if (res.status === "error" && res.error !== "annullato") {
      setError(t("Ai.Builtin.DownloadFailed", { detail: res.error }));
    }
    refresh();
  }

  async function remove() {
    setError(null);
    const res = await commands.localAiDelete();
    if (res.status === "error") setError(res.error);
    refresh();
  }

  if (!status) return null;
  if (!status.supported) {
    return (
      <Text size="sm" c="dimmed">
        {t("Ai.Builtin.Unsupported")}
      </Text>
    );
  }

  const downloading = busy || status.downloading;
  return (
    <Stack gap="sm">
      <Group gap="sm">
        {status.installed ? (
          <Badge color="teal" variant="light">
            {t("Ai.Builtin.Ready")}
          </Badge>
        ) : (
          <Badge color="gray" variant="light">
            {t("Ai.Builtin.NotDownloaded")}
          </Badge>
        )}
        {status.running && (
          <Badge color="blue" variant="light">
            {t("Ai.Builtin.Running")}
          </Badge>
        )}
        <Text size="sm" c="dimmed">
          {t("Ai.Model")}: {status.model}
        </Text>
      </Group>
      <Text size="sm" c="dimmed">
        {status.installed
          ? t("Ai.Builtin.InstalledHint", { size: mb(status.diskBytes) })
          : t("Ai.Builtin.DownloadHint", { size: mb(status.downloadBytes) })}
      </Text>
      {downloading && (
        <Group gap="sm" wrap="nowrap">
          <Progress value={progress.progress} flex={1} animated />
          <Text size="xs" c="dimmed" w={40}>
            {Math.round(progress.progress)}%
          </Text>
        </Group>
      )}
      <Group gap="sm">
        {downloading ? (
          <Button variant="default" onClick={() => commands.localAiCancel()}>
            {t("Ai.Builtin.Cancel")}
          </Button>
        ) : (
          !status.installed && (
            <Button leftSection={<IconDownload size="1rem" />} onClick={download}>
              {t("Ai.Builtin.Download", { size: mb(status.downloadBytes) })}
            </Button>
          )
        )}
        {status.installed && !downloading && (
          <Button
            variant="default"
            color="red"
            leftSection={<IconTrash size="1rem" />}
            onClick={remove}
          >
            {t("Ai.Builtin.Delete")}
          </Button>
        )}
      </Group>
      {error && (
        <Text size="sm" c="red">
          {error}
        </Text>
      )}
    </Stack>
  );
}

/** Byte in MB, arrotondati. */
function mb(bytes: number): string {
  return `${Math.round(bytes / 1e6)} MB`;
}
