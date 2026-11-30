import {
  ActionIcon,
  Center,
  Divider,
  Group,
  Paper,
  ScrollArea,
  Select,
  SimpleGrid,
  Stack,
  Text,
  ThemeIcon,
  Title,
  Tooltip,
} from "@mantine/core";
import { IconAi, IconPlus, IconStar, IconStarFilled } from "@tabler/icons-react";
import { useNavigate } from "@tanstack/react-router";
import { useAtom } from "jotai";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import GenericCard from "@/components/common/GenericCard";
import {
  type AiEntry,
  addAi,
  aiList,
  coachConfigAtom,
  newAi,
  removeAi,
  setDefaultAi,
  updateAi,
} from "@/components/panels/coach/coach";
import {
  isLocalUrl,
  PROVIDER_IDS,
  PROVIDERS,
  type ProviderId,
  providerLabel,
} from "@/components/panels/coach/providers";
import { Route } from "@/routes/ai";
import AiSettingsPanel from "./AiSettingsPanel";
import ProviderLogo from "./ProviderLogo";

// Pagina "Intelligenza artificiale" (fork), nella barra a sinistra sotto "Motori", con la stessa
// struttura della pagina dei motori:
// - a sinistra, in alto, l'elenco dei fornitori e il "+" per aggiungerne uno; sotto, una scheda
//   per ogni AI aggiunta, con la stellina dell'AI predefinita (quella che usa il Coach);
// - a destra le impostazioni dell'AI selezionata.
export default function AiPage() {
  const { t } = useTranslation();
  const [config, setConfig] = useAtom(coachConfigAtom);
  const { ais, defaultId } = aiList(config);
  // Le modifiche partono sempre dalle impostazioni più recenti (setConfig con funzione): una
  // risposta del server arrivata in ritardo non cancella quello che si è scritto nel frattempo.
  const [type, setType] = useState<ProviderId>("lmstudio");
  const { selected } = Route.useSearch();
  const navigate = useNavigate();
  const setSelected = (id: string | null) => {
    navigate({ to: "/ai", search: { selected: id ?? undefined } });
  };
  const selectedAi = ais.find((a) => a.id === selected);

  const label = (id: ProviderId) => providerLabel(id, t);
  const group = (g: "local" | "cloud" | "other") =>
    PROVIDER_IDS.filter((id) => PROVIDERS[id].group === g).map((id) => ({
      value: id,
      label: label(id),
    }));

  // Aggiunge il fornitore scelto nell'elenco e apre subito le sue impostazioni.
  function add() {
    const ai = newAi(type, label(type));
    setConfig((c) => addAi(c, ai));
    setSelected(ai.id);
  }

  return (
    <Stack h="100%">
      <Group align="baseline" py="sm" pl="lg">
        <Title>{t("Ai.Title")}</Title>
      </Group>
      <Group grow flex={1} style={{ overflow: "hidden" }} align="start" px="md" pb="md">
        <Paper withBorder style={{ borderWidth: 2 }} h="100%">
          <Stack gap={0} h="100%" style={{ overflow: "hidden" }}>
            <Group p="xs" gap="xs">
              <Select
                size="sm"
                style={{ flexGrow: 1 }}
                allowDeselect={false}
                leftSection={<ProviderLogo type={type} url={PROVIDERS[type].url} size={18} />}
                renderOption={({ option }) => (
                  <Group gap="xs" wrap="nowrap">
                    <ProviderLogo
                      type={option.value as ProviderId}
                      url={PROVIDERS[option.value as ProviderId].url}
                      size={18}
                    />
                    <Text size="sm">{option.label}</Text>
                  </Group>
                )}
                value={type}
                onChange={(v) => v && setType(v as ProviderId)}
                data={[
                  { group: t("Coach.Settings.GroupLocal"), items: group("local") },
                  { group: t("Coach.Settings.GroupCloud"), items: group("cloud") },
                  { group: t("Coach.Settings.GroupOther"), items: group("other") },
                ]}
              />
              <Tooltip label={t("Ai.Add")}>
                <ActionIcon variant="default" size="lg" onClick={add}>
                  <IconPlus size="1rem" />
                </ActionIcon>
              </Tooltip>
            </Group>
            <Divider />
            <ScrollArea flex={1}>
              <SimpleGrid cols={{ base: 1, md: 2 }} spacing={{ base: "md", md: "sm" }} p="xs">
                {ais.map((ai) => (
                  <GenericCard
                    id={ai.id}
                    key={ai.id}
                    isSelected={selected === ai.id}
                    setSelected={setSelected}
                    Header={
                      <AiCardHeader
                        ai={ai}
                        isDefault={ai.id === defaultId}
                        makeDefault={() => setConfig((c) => setDefaultAi(c, ai.id))}
                      />
                    }
                    stats={[
                      {
                        label: t("Ai.Model"),
                        value:
                          ai.model ||
                          (ai.type === "builtin" ? t("Ai.Builtin.NotDownloaded") : t("Ai.NoModel")),
                      },
                      {
                        label: t("Ai.Type"),
                        value: isLocalUrl(ai.url) ? t("Ai.Local") : t("Ai.Cloud"),
                      },
                    ]}
                  />
                ))}
              </SimpleGrid>
            </ScrollArea>
            {ais.length === 0 && (
              <Center h="100%">
                <Stack align="center" gap="sm">
                  <ThemeIcon size={64} radius="100%" variant="light" color="gray">
                    <IconAi size={32} />
                  </ThemeIcon>
                  <Text c="dimmed" fw={500} ta="center">
                    {t("Ai.Empty")}
                  </Text>
                  <Text c="dimmed" size="sm" ta="center">
                    {t("Ai.EmptyHint")}
                  </Text>
                </Stack>
              </Center>
            )}
          </Stack>
        </Paper>
        <Paper withBorder style={{ borderWidth: 2 }} p="md" h="100%">
          {selectedAi ? (
            <ScrollArea h="100%" offsetScrollbars>
              {/* key: le impostazioni ripartono da zero quando cambia la scheda selezionata */}
              <AiSettingsPanel
                key={selectedAi.id}
                ai={selectedAi}
                isDefault={selectedAi.id === defaultId}
                update={(patch) => setConfig((c) => updateAi(c, selectedAi.id, patch))}
                makeDefault={() => setConfig((c) => setDefaultAi(c, selectedAi.id))}
                remove={() => {
                  setConfig((c) => removeAi(c, selectedAi.id));
                  setSelected(null);
                }}
              />
            </ScrollArea>
          ) : (
            <Center h="100%">
              <Stack align="center" gap="sm">
                <ThemeIcon size={80} radius="100%" variant="light" color="gray">
                  <IconAi size={40} />
                </ThemeIcon>
                <Text c="dimmed" fw={500} size="lg">
                  {t("Ai.NoSelection")}
                </Text>
              </Stack>
            </Center>
          )}
        </Paper>
      </Group>
    </Stack>
  );
}

/** Intestazione della scheda: icona del tipo, nome, indirizzo e stellina della predefinita. */
function AiCardHeader({
  ai,
  isDefault,
  makeDefault,
}: {
  ai: AiEntry;
  isDefault: boolean;
  makeDefault: () => void;
}) {
  const { t } = useTranslation();
  // Sotto il nome: l'indirizzo del server, o "nell'app" per l'AI integrata.
  let host = ai.type === "builtin" ? t("Ai.Builtin.Where") : ai.url;
  try {
    if (ai.type !== "builtin") host = new URL(ai.url).host;
  } catch {}
  return (
    <Group wrap="nowrap" justify="space-between" align="flex-start">
      <Group wrap="nowrap" style={{ minWidth: 0 }}>
        <ProviderLogo type={ai.type} url={ai.url} size="2.5rem" />
        <Stack gap={0} style={{ minWidth: 0 }}>
          <Text fw="bold" lineClamp={1}>
            {ai.name}
          </Text>
          <Text size="xs" c="dimmed" lineClamp={1}>
            {host}
          </Text>
        </Stack>
      </Group>
      <Tooltip label={isDefault ? t("Ai.IsDefault") : t("Ai.MakeDefault")}>
        <ActionIcon
          variant="subtle"
          color={isDefault ? "yellow" : "gray"}
          onClick={(e) => {
            // Solo la stellina: il clic non seleziona la scheda.
            e.stopPropagation();
            makeDefault();
          }}
        >
          {isDefault ? <IconStarFilled size="1.2rem" /> : <IconStar size="1.2rem" />}
        </ActionIcon>
      </Tooltip>
    </Group>
  );
}
