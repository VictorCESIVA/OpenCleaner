interface AppIconProps {
  name: string;
  src?: string | null;
  size?: number;
}

export function AppIcon({ name, src, size = 32 }: AppIconProps) {
  const letter = (name.trim()[0] ?? "?").toUpperCase();

  return (
    <div
      className="rounded-lg border flex items-center justify-center shrink-0 overflow-hidden"
      style={{
        width: size,
        height: size,
        backgroundColor: src ? "var(--oc-input)" : "var(--oc-card-elevated)",
        borderColor: "var(--oc-border)",
      }}
    >
      {src ? (
        <img
          src={src}
          alt=""
          className="w-[72%] h-[72%] object-contain"
          draggable={false}
        />
      ) : (
        <span className="text-xs font-semibold" style={{ color: "var(--oc-text-muted)" }}>
          {letter}
        </span>
      )}
    </div>
  );
}
