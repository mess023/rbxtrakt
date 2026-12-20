/**
 * The manual drop correction, at the foot of the Info tab: "Track has drop",
 * "Drops at:" in `mm:ss.x`, and "Reset to auto". Both elements show the
 * automatic outcome until the user changes them; the correction itself is
 * stored by the backend in RBXport's own file and feeds the Preview sort.
 *
 * Device (USB) tracks are never sent to the backend: their ids can equal a
 * collection id, so the block is shown disabled without a call.
 */
import { useEffect, useRef, useState } from "react";

import { getBackend } from "@/ipc/client";
import type { Backend, DropUnsupportedReason, TrackDrop } from "@/ipc/types";
import { formatDropTime, parseDropTime } from "@/lib/dropTime";
import { errorMessage } from "@/lib/errorMessage";
import { useTooltip } from "@/store/usePreferences";
import styles from "./DropOverride.module.css";

const UNSUPPORTED_HINT: Record<DropUnsupportedReason, string> = {
  looseFile: "This file is not in the collection, so its drop cannot be stored.",
  notInLibrary: "Drops can only be corrected for tracks in the collection.",
  noLength: "The track has no length, so a drop time cannot be set.",
};

const DROP_HINT =
  "Drop: where the continuous beat starts, the end of the build-up. Tick it when the track has one; the Preview sort uses this before the automatic result.";
const TIME_HINT = "Time of the drop as mm:ss.x, where x is a tenth of a second.";
const TIME_LOCKED_HINT = "The drop time can only be changed when the track has a drop.";
const TIME_INVALID_HINT =
  "Not a valid time. Use mm:ss.x, from 00:00.0 up to the length of the track. The previous value is kept.";
const RESET_HINT = "Removes your correction; the automatic result shows again.";
const FAILED_NOTICE = "The drop correction could not be read or saved. Details are in the status log.";
const UNAVAILABLE_HINT = "The drop correction is not available for this track right now.";
const UNSAVED_NOTICE = "The correction could not be written to disk and holds until the app closes.";

const DEVICE_TRACK: TrackDrop = {
  supported: false, reason: "notInLibrary", lengthTenths: 0, auto: { outcome: "notAnalysed" }, override: null, saved: true, generation: 0,
};

export function DropOverride({ trackId, device, libraryGeneration }: {
  trackId: string;
  /** The track comes from a device source: no call, the block stays disabled. */
  device: boolean;
  libraryGeneration: number;
}) {
  const tip = useTooltip();
  const [drop, setDrop] = useState<TrackDrop | null>(null);
  /** Ticked, but no time yet: nothing is stored until a valid one is typed. */
  const [pending, setPending] = useState(false);
  /** The last known drop time, kept so unticking and ticking again restores it. */
  const [last, setLast] = useState<number | null>(null);
  /** Text typed into the time field and not yet committed. */
  const [draft, setDraft] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const [failed, setFailed] = useState(false);
  const mounted = useRef(true);
  const abandoned = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  /** Takes an answer; a user-initiated one also drops the draft and the pending tick. */
  const apply = (d: TrackDrop, fromUser: boolean) => {
    setDrop(d);
    setFailed(false);
    if (fromUser) {
      setPending(false);
      setDraft(null);
    }
    const auto = d.auto.outcome === "drop" ? d.auto.tenths : null;
    if (d.override === null) setLast(auto);
    else if (d.override.hasDrop) setLast(d.override.tenths);
    else setLast((prev) => prev ?? auto);
  };

  const report = (error: unknown) => {
    void getBackend().then((b) => b.logStatusMessage(true, errorMessage(error))).catch(() => {});
  };

  // Read again when the track or the library changes; an answer that lands
  // after the selection moved on is dropped.
  useEffect(() => {
    if (device) {
      setDrop(DEVICE_TRACK);
      return;
    }
    let live = true;
    void getBackend()
      .then((b) => b.trackDrop(trackId))
      .then((d) => {
        if (live) apply(d, false);
      })
      .catch((error: unknown) => {
        if (live) {
          setDrop(null);
          setFailed(true);
        }
        report(error);
      });
    return () => {
      live = false;
    };
    // `apply` and `report` only use setters and the backend.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trackId, device, libraryGeneration]);

  const run = (call: (b: Backend) => Promise<TrackDrop>) => {
    void getBackend()
      .then(call)
      .then((d) => {
        if (mounted.current) apply(d, true);
      })
      .catch((error: unknown) => {
        if (mounted.current) setFailed(true);
        report(error);
      });
  };

  const supported = drop?.supported === true;
  const override = drop?.override ?? null;
  const auto = drop?.auto;
  const autoTenths = auto?.outcome === "drop" ? auto.tenths : null;
  const checked = pending || (override !== null ? override.hasDrop : autoTenths !== null);
  const tenths = override === null ? autoTenths ?? last : override.hasDrop ? override.tenths : last;
  const shown = draft ?? (tenths === null ? "" : formatDropTime(tenths));
  const reason = drop && !drop.supported && drop.reason
    ? UNSUPPORTED_HINT[drop.reason]
    : !supported && drop === null && failed ? UNAVAILABLE_HINT : undefined;

  const toggle = (next: boolean) => {
    if (!supported) return;
    setInvalid(false);
    if (!next) {
      if (pending) setPending(false);
      else run((b) => b.setTrackDrop(trackId, false, null));
    } else if (last !== null) {
      run((b) => b.setTrackDrop(trackId, true, last));
    } else {
      setPending(true);
    }
  };

  const commit = () => {
    if (draft === null || !drop) return;
    const parsed = parseDropTime(draft);
    setDraft(null);
    if (parsed === null || parsed > drop.lengthTenths) {
      setInvalid(true);
      return;
    }
    if (!pending && parsed === tenths) return;
    run((b) => b.setTrackDrop(trackId, true, parsed));
  };

  const timeTitle = invalid ? TIME_INVALID_HINT : checked ? TIME_HINT : TIME_LOCKED_HINT;
  return (
    <div
      className={styles.drop}
      role="group"
      aria-label="Drop"
      title={tip(reason)}
      data-unsupported={!supported && (drop !== null || failed) ? "" : undefined}
    >
      <div className={styles.row} title={tip(reason ?? DROP_HINT)}>
        <input
          id="info-field-hasDrop"
          type="checkbox"
          className={styles.check}
          checked={checked}
          disabled={!supported}
          onChange={(e) => toggle(e.target.checked)}
        />
        <label className={styles.label} htmlFor="info-field-hasDrop">Track has drop</label>
      </div>
      <div className={styles.row}>
        <label className={styles.label} htmlFor="info-field-dropTime" title={tip(reason ?? TIME_HINT)}>Drops at:</label>
        <input
          id="info-field-dropTime"
          className={styles.time}
          value={shown}
          disabled={!supported || !checked}
          placeholder="mm:ss.x"
          aria-invalid={invalid || undefined}
          data-invalid={invalid ? "" : undefined}
          title={tip(reason ?? timeTitle)}
          onChange={(e) => {
            setInvalid(false);
            setDraft(e.target.value);
          }}
          onBlur={() => {
            if (abandoned.current) {
              abandoned.current = false;
              return;
            }
            commit();
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commit();
              abandoned.current = true;
              e.currentTarget.blur();
            } else if (e.key === "Escape") {
              abandoned.current = true;
              setDraft(null);
              setInvalid(false);
              e.currentTarget.blur();
            }
          }}
        />
        <button
          type="button"
          className={styles.reset}
          disabled={!supported || override === null}
          title={tip(RESET_HINT)}
          onClick={() => {
            setInvalid(false);
            run((b) => b.resetTrackDrop(trackId));
          }}
        >
          Reset to auto
        </button>
      </div>
      {failed ? <p className={styles.note} role="status">{FAILED_NOTICE}</p> : null}
      {drop && !drop.saved ? <p className={styles.note} role="status">{UNSAVED_NOTICE}</p> : null}
    </div>
  );
}
