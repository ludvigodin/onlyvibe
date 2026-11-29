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
  return (
    <div className="liquid-nearby">
      <button
        type="button"
        className="hud-link liquid-nearby-toggle"
        aria-expanded={open}
        onClick={onToggle}
      >
        {open ? "Hide nearby" : "Nearby"}
      </button>
      {open && (
        <ul className="liquid-nearby-list" aria-label="Nearby proposals">
          {items.length === 0 && (
            <li className="liquid-nearby-empty">No proposals nearby</li>
          )}
          {items.map((b) => (
            <li key={b.id}>
              <button
                type="button"
                className={
                  selectedId === b.id
                    ? "liquid-nearby-item is-selected"
                    : "liquid-nearby-item"
                }
                onClick={() => onSelect(selectedId === b.id ? null : b.id)}
                onDoubleClick={() => {
                  if (b.status === "ready" && b.objectId) onConfirm(b.id);
                }}
              >
                <span className="liquid-nearby-status">{b.status}</span>
                <span className="liquid-nearby-title">{b.title}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
