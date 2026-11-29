import { useId } from "react";
import type { LiquidBlob } from "../sim/types";

type Props = {
  items: LiquidBlob[];
  selectedId: string | null;
  onSelect: (id: string | null) => void;
  onConfirm: (id: string) => void;
  open: boolean;
  onToggle: () => void;
};

export function NearbyList({
  items,
  selectedId,
  onSelect,
  onConfirm,
  open,
  onToggle,
}: Props) {
  const panelId = useId();

  return (
    <div className="liquid-nearby">
      <button
        type="button"
        className="liquid-nearby-toggle"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={onToggle}
      >
        Nearby proposals
      </button>
      {open && (
        <ul
          id={panelId}
          className="liquid-nearby-list"
          aria-label="Nearby proposals"
        >
          {items.length === 0 && (
            <li className="liquid-nearby-empty">No proposals nearby</li>
          )}
          {items.map((blob) => {
            const selected = selectedId === blob.id;
            const canApply =
              blob.status === "ready" && blob.phase.kind === "free";
            return (
              <li key={blob.id}>
                <button
                  type="button"
                  className="liquid-nearby-item"
                  aria-expanded={selected}
                  onClick={() => onSelect(selected ? null : blob.id)}
                  onDoubleClick={() => {
                    if (canApply) onConfirm(blob.id);
                  }}
                >
                  <span
                    className="liquid-nearby-status"
                    data-status={blob.status}
                  >
                    {blob.status}
                  </span>
                  <span className="liquid-nearby-title">{blob.title}</span>
                </button>
                {selected && (
                  <div className="liquid-nearby-detail">
                    {blob.subtitle && <p>{blob.subtitle}</p>}
                    {blob.detail && blob.detail !== blob.subtitle && (
                      <p>{blob.detail}</p>
                    )}
                    {canApply && (
                      <button type="button" onClick={() => onConfirm(blob.id)}>
                        Apply proposal
                      </button>
                    )}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
