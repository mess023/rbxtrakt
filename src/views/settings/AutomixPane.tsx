/**
 * AutoMix: how the next track of the Queue panel is mixed into the one that
 * plays. Ours, with no rekordbox pane behind it; rekordbox's own Automix is
 * another feature.
 *
 * Both sliders show their whole scale, and the value they are on above it.
 * The low swap has to come before the end of the mix, so its scale is dim
 * from the mix length on, and a shorter mix takes the swap point down with it.
 * What the numbers do is in `docs/reference/automix.md`.
 */
import { useTranslation } from "@/i18n";
import { LOW_SWAP_BEATS, lowSwapChoices, lowSwapWithin, MIX_BEATS } from "@/lib/preferences";
import { usePreferencesContext } from "@/store/usePreferences";
import { Section, Slider, Sub, Toggle } from "./controls";

export function AutomixPane() {
  const t = useTranslation();
  const { preferences, update } = usePreferencesContext();
  const automix = preferences.automix;
  const set = (patch: Partial<typeof automix>) => update("automix", patch);
  // Stored below the mix length already; held there for a set that came another way.
  const swap = lowSwapWithin(automix.lowSwapBeats, automix.mixBeats);
  // The word alone is the key, as "seconds" is: a "{count} beats" key would
  // also match every other text that ends in "beats", such as a keymap name.
  const beats = (count: number) => `${count} ${t("beats")}`;

  return (
    <>
      <Section
        title="Mix length"
        tooltip="Mix length: how many beats the crossfader takes to go from the playing track to the next one. The tempo moves over in twice as many beats."
      >
        <Sub>{beats(automix.mixBeats)}</Sub>
        <Slider
          label="Mix length"
          value={MIX_BEATS.indexOf(automix.mixBeats)}
          steps={MIX_BEATS.length}
          ends={MIX_BEATS.map(String)}
          valueText={beats(automix.mixBeats)}
          onChange={(stop) => {
            const mixBeats = MIX_BEATS[stop] ?? automix.mixBeats;
            set({ mixBeats, lowSwapBeats: lowSwapWithin(swap, mixBeats) });
          }}
        />
      </Section>
      <Section
        title="Low swap"
        tooltip="Low swap: the next track comes in with its low band killed. At the swap point its low comes on and the playing track's low is killed until the end of the mix, so two basslines never sound together. The swap point is always before the end of the mix."
      >
        <Toggle
          label="Swap the low band during the mix"
          checked={automix.lowSwap}
          onChange={(lowSwap) => set({ lowSwap })}
        />
        <Sub dim={!automix.lowSwap}>{t("Swap after {count} beats", { count: swap })}</Sub>
        <Slider
          label="Low swap point"
          value={LOW_SWAP_BEATS.indexOf(swap)}
          steps={LOW_SWAP_BEATS.length}
          ends={LOW_SWAP_BEATS.map(String)}
          limit={lowSwapChoices(automix.mixBeats).length}
          valueText={beats(swap)}
          disabled={!automix.lowSwap}
          onChange={(stop) => set({ lowSwapBeats: lowSwapWithin(LOW_SWAP_BEATS[stop] ?? swap, automix.mixBeats) })}
        />
      </Section>
    </>
  );
}
