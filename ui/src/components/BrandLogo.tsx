export function BrandLogo({ size = 28 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className="shrink-0"
    >
      <rect
        x="2"
        y="2"
        width="60"
        height="60"
        rx="14"
        fill="var(--oc-card-elevated)"
        stroke="var(--oc-border-strong)"
        strokeWidth="2.5"
      />
      <path
        d="M42.5 22.8A14.5 14.5 0 1 0 42.5 41.2"
        stroke="var(--oc-accent)"
        strokeWidth="6"
        strokeLinecap="round"
      />
      <circle cx="45.5" cy="32" r="3.6" fill="var(--oc-accent)" />
    </svg>
  );
}
