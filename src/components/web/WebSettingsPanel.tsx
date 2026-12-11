// Fork (sezione web): pannello "Sezione web" delle Impostazioni. Accende e spegne il server,
// sceglie password e porta e mostra gli indirizzi (con il codice QR) da aprire dal telefono.
import {
  Alert,
  Anchor,
  Badge,
  Button,
  Group,
  Image,
  NumberInput,
  PasswordInput,
  Stack,
  Switch,
  Text,
} from "@mantine/core";
import { useAtom } from "jotai";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type WebStatus } from "@/bindings";
import { webSettingsAtom } from "./webSettings";

export default function WebSettingsPanel() {
  const { t } = useTranslation();
  const [settings, setSettings] = useAtom(webSettingsAtom);
  const [password, setPassword] = useState(settings.password);
  const [port, setPort] = useState<number>(settings.port);
  const [status, setStatus] = useState<WebStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    commands.webStatus().then(setStatus);
  }, []);

  const changed = password !== settings.password || port !== settings.port;
  const valid = password.trim().length >= 4 && port >= 1024 && port <= 65535;

  async function start() {
    setBusy(true);
    setError(null);
    const res = await commands.webStart(port, password);
    setBusy(false);
    if (res.status === "error") {
      setError(res.error);
      return;
    }
    setStatus(res.data);
    setSettings({ enabled: true, port, password });
  }

  async function stop() {
    setBusy(true);
    setStatus(await commands.webStop());
    setBusy(false);
    setSettings({ ...settings, enabled: false });
  }

  const running = !!status?.running;

  return (
    <Stack gap="md" maw={560}>
      <Switch
        label={t("WebSettings.Enable")}
        description={t("WebSettings.EnableDesc")}
        checked={running}
        disabled={busy || (!running && !valid)}
        onChange={(e) => (e.currentTarget.checked ? start() : stop())}
      />
      <PasswordInput
        label={t("WebSettings.Password")}
        description={t("WebSettings.PasswordDesc")}
        value={password}
        onChange={(e) => setPassword(e.currentTarget.value)}
        error={
          password.length > 0 && password.trim().length < 4 ? t("WebSettings.PasswordShort") : null
        }
      />
      <NumberInput
        label={t("WebSettings.Port")}
        value={port}
        min={1024}
        max={65535}
        allowDecimal={false}
        onChange={(v) => setPort(typeof v === "number" ? v : Number(v) || 0)}
        w={160}
      />
      {running && changed && (
        <Button w="fit-content" loading={busy} disabled={!valid} onClick={start}>
          {t("WebSettings.Apply")}
        </Button>
      )}
      {error && <Alert color="red">{error}</Alert>}

      {running && status && (
        <Stack gap="xs">
          <Group gap="xs">
            <Badge color="green">{t("WebSettings.Running")}</Badge>
            <Text size="sm" c="dimmed">
              {t("WebSettings.OpenFrom")}
            </Text>
          </Group>
          {status.urls.map((url) => (
            <Anchor key={url} href={url} target="_blank" ff="monospace" size="sm">
              {url}
            </Anchor>
          ))}
          {status.qrSvg && (
            <Image
              src={`data:image/svg+xml;utf8,${encodeURIComponent(status.qrSvg)}`}
              w={200}
              h={200}
              radius="sm"
              alt="QR"
            />
          )}
        </Stack>
      )}

      <Text size="xs" c="dimmed" style={{ whiteSpace: "pre-line" }}>
        {t("WebSettings.Notes")}
      </Text>
    </Stack>
  );
}
