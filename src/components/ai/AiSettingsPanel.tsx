import {
  Anchor,
  Badge,
  Button,
  Divider,
  Group,
  Loader,
  PasswordInput,
  Select,
  Stack,
  Switch,
  Text,
  TextInput,
} from "@mantine/core";
import { IconStar, IconStarFilled } from "@tabler/icons-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { type AiEntry, coachErrorMessage, reasoningOn } from "@/components/panels/coach/coach";
import {
  isLocalUrl,
  PROVIDERS,
  pickModel,
  providerLabel,
  visibleModels,
} from "@/components/panels/coach/providers";
import BuiltinAiPanel from "./BuiltinAiPanel";
import ProviderLogo from "./ProviderLogo";

// Impostazioni dell'AI selezionata nella pagina "Intelligenza artificiale" (colonna destra):
// nome, fornitore, indirizzo, chiave, modello e verifica della connessione. Per l'AI integrata,
// al posto della connessione, lo scaricamento del modello (BuiltinAiPanel).
export default function AiSettingsPanel({
  ai,
  isDefault,
  update,
  makeDefault,
  remove,
}: {
  ai: AiEntry;
  isDefault: boolean;
  update: (patch: Partial<AiEntry>) => void;
  makeDefault: () => void;
  remove: () => void;
}) {
  const { t } = useTranslation();
  const preset = PROVIDERS[ai.type];
  // Modelli offerti dal server; null = elenco non ancora caricato.
  const [models, setModels] = useState<string[] | null>(null);
  const [status, setStatus] = useState<{ ok: boolean; text: string } | null>(null);
  const [checking, setChecking] = useState(false);
  // Numero dell'ultima richiesta: le risposte arrivate dopo una modifica di indirizzo o chiave
  // (o dopo una richiesta più recente) vengono ignorate.
  const request = useRef(0);

  // Interroga il server (GET /models): verifica indirizzo e chiave, riempie la tendina dei
  // modelli e, se il modello scelto non c'è, ne propone uno adatto.
  async function checkServer() {
    const id = ++request.current;
    setStatus(null);
    setChecking(true);
    const res = await commands.coachListModels(
      ai.url,
      ai.apiKey.trim() || null,
      preset.keyCheckPath ?? null,
    );
    if (id !== request.current) return;
    setChecking(false);
    if (res.status === "ok") {
      const list = visibleModels(ai.type, res.data);
      setModels(list);
      const model = pickModel(ai.type, ai.model, list);
      if (model !== ai.model) update({ model });
      setStatus({ ok: true, text: t("Coach.Settings.Connected", { n: list.length }) });
    } else {
      setModels([]);
      setStatus({ ok: false, text: coachErrorMessage(res.error, t) });
    }
  }

  // Elenco caricato subito per le AI locali e per quelle cloud che hanno già la chiave; per le
  // altre quando si apre la tendina o si preme "Verifica connessione". La pagina ricrea questo
  // pannello a ogni cambio di scheda, quindi basta farlo all'apertura.
  useEffect(() => {
    if (ai.type === "builtin") return;
    if (ai.url && (isLocalUrl(ai.url) || ai.apiKey.trim() || !preset.needsKey)) checkServer();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- solo all'apertura del pannello
  }, []);

  /** Indirizzo o chiave cambiati: l'elenco dei modelli va ricaricato. */
  function changeConnection(patch: Partial<AiEntry>) {
    request.current++;
    setModels(null);
    setStatus(null);
    setChecking(false);
    update(patch);
  }

  // Il modello scelto resta visibile anche prima che l'elenco sia caricato.
  const options = models ?? [];
  const modelOptions = ai.model && !options.includes(ai.model) ? [ai.model, ...options] : options;

  const showKey = preset.needsKey || ai.type === "custom";

  return (
    <Stack>
      <Divider variant="dashed" label={t("Common.GeneralSettings")} />
      <Group grow align="flex-start">
        <TextInput
          label={t("Common.Name")}
          value={ai.name}
          onChange={(e) => update({ name: e.currentTarget.value })}
        />
        <TextInput
          label={t("Coach.Settings.Provider")}
          value={providerLabel(ai.type, t)}
          leftSection={<ProviderLogo type={ai.type} url={ai.url} size={18} />}
          readOnly
        />
      </Group>
      <Text size="sm" c="dimmed">
        {t(`Coach.Provider.${ai.type}`)}
      </Text>
      {/* Avviso privacy: vale per ogni server che non è sul computer, anche quelli personalizzati. */}
      {ai.url && !isLocalUrl(ai.url) && (
        <Text size="sm" c="yellow">
          {t("Coach.Settings.CloudPrivacy")}
        </Text>
      )}

      {ai.type === "builtin" ? (
        <>
          <Divider variant="dashed" label={t("Ai.Builtin.Section")} />
          <BuiltinAiPanel model={ai.model} onModel={(model) => update({ model })} />
        </>
      ) : (
        <>
          <Divider variant="dashed" label={t("Ai.Connection")} />
          <TextInput
            label={t("Coach.Settings.Url")}
            value={ai.url}
            onChange={(e) => changeConnection({ url: e.currentTarget.value })}
          />
          {showKey && (
            <PasswordInput
              label={t("Coach.Settings.ApiKey")}
              description={
                preset.keyUrl && (
                  <Anchor
                    size="xs"
                    component="button"
                    type="button"
                    onClick={() => preset.keyUrl && openUrl(preset.keyUrl)}
                  >
                    {t("Coach.Settings.GetKey")}
                  </Anchor>
                )
              }
              value={ai.apiKey}
              onChange={(e) => changeConnection({ apiKey: e.currentTarget.value })}
            />
          )}
          <Select
            label={t("Coach.Settings.Model")}
            placeholder={checking ? t("Ai.LoadingModels") : t("Coach.Settings.ModelHint")}
            data={modelOptions}
            value={ai.model || null}
            onChange={(model) => model && update({ model })}
            allowDeselect={false}
            maxDropdownHeight={300}
            nothingFoundMessage={checking ? t("Ai.LoadingModels") : t("Ai.NoModels")}
            rightSection={checking ? <Loader size="xs" /> : undefined}
            onDropdownOpen={() => {
              if (models === null && !checking) checkServer();
            }}
          />
          <Group gap="sm">
            <Button variant="default" loading={checking} onClick={checkServer}>
              {t("Coach.Settings.Check")}
            </Button>
            {status && (
              <Text size="sm" c={status.ok ? "teal" : "red"}>
                {status.text}
              </Text>
            )}
          </Group>
          {/* Ragionamento prima della risposta: più preciso ma molto più lento. Spento si invia
              reasoning_effort "none"; conta solo per i modelli che ragionano. */}
          <Switch
            label={t("Ai.Reasoning")}
            description={t("Ai.ReasoningHint")}
            checked={reasoningOn(ai)}
            onChange={(e) => update({ reasoning: e.currentTarget.checked })}
          />
        </>
      )}

      <Divider />
      <Group justify="space-between">
        {isDefault ? (
          <Badge
            size="lg"
            variant="light"
            color="yellow"
            leftSection={<IconStarFilled size="0.9rem" />}
          >
            {t("Ai.IsDefault")}
          </Badge>
        ) : (
          <Button variant="default" leftSection={<IconStar size="1rem" />} onClick={makeDefault}>
            {t("Ai.MakeDefault")}
          </Button>
        )}
        <Button color="red" onClick={remove}>
          {t("Common.Remove")}
        </Button>
      </Group>
    </Stack>
  );
}
