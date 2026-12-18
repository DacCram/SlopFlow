import React from "react";

interface CardProps {
  title: string;
  hint?: string;
  action?: React.ReactNode;
  children: React.ReactNode;
}

/** Shared Home card: same surface and heading style as SettingsGroup. */
export const Card: React.FC<CardProps> = ({
  title,
  hint,
  action,
  children,
}) => (
  <section className="space-y-2">
    <div className="flex items-end justify-between gap-3 px-4">
      <div>
        <h2 className="text-xs font-medium text-ink-3 uppercase tracking-wide">
          {title}
        </h2>
        {hint && <p className="text-xs text-ink-3 mt-1">{hint}</p>}
      </div>
      {action}
    </div>
    <div className="bg-background border border-line rounded-lg">
      {children}
    </div>
  </section>
);
