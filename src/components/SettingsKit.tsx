import React from "react";

/**
 * The settings surface, in one place.
 *
 * Cards own the outline, rows own the hairline between them, and nothing else
 * draws a border. Spacing comes from a single scale (8 / 12 / 16 / 20 / 24) so
 * two cards placed next to each other can never look like one card with an
 * accident in the middle.
 */

export const SettingsCard: React.FC<{
  children: React.ReactNode;
  className?: string;
  /** Staggers the entrance of stacked cards without any layout work. */
  index?: number;
}> = ({ children, className = "", index }) => (
  <div
    className={`settings-card enter-rise ${className}`}
    style={index === undefined ? undefined : { animationDelay: `${Math.min(index, 6) * 35}ms` }}
  >
    {children}
  </div>
);

export const SettingsGroup: React.FC<{
  title?: string;
  description?: string;
  children: React.ReactNode;
  className?: string;
}> = ({ title, description, children, className = "" }) => (
  <section className={`grid gap-2 ${className}`}>
    {(title || description) && (
      <header className="px-1">
        {title && <h3 className="settings-group-label">{title}</h3>}
        {description && <p className="settings-hint mt-0.5">{description}</p>}
      </header>
    )}
    {children}
  </section>
);

/** A label, an optional hint, and the control that belongs to it. */
export const SettingsRow: React.FC<{
  label: React.ReactNode;
  hint?: React.ReactNode;
  htmlFor?: string;
  control?: React.ReactNode;
  children?: React.ReactNode;
  /** Puts the children under the label, full width, instead of beside it. */
  stacked?: boolean;
  /** A quieter row: no label weight, used for hints and actions. */
  muted?: boolean;
  className?: string;
}> = ({ label, hint, htmlFor, control, children, stacked = false, muted = false, className = "" }) => {
  const labelClass = muted ? "settings-hint" : "settings-label";
  const text = (
    <div className="settings-row-text">
      {htmlFor
        ? <label htmlFor={htmlFor} className={labelClass}>{label}</label>
        : <span className={labelClass}>{label}</span>}
      {hint && <p className="settings-hint">{hint}</p>}
    </div>
  );

  if (stacked) {
    return (
      <div className={`settings-row settings-row-stacked ${className}`}>
        <div className="flex w-full items-start justify-between gap-4">
          {text}
          {control}
        </div>
        {children && <div className="settings-row-body">{children}</div>}
      </div>
    );
  }

  return (
    <div className={`settings-row ${className}`}>
      {children ?? text}
      {control}
    </div>
  );
};

/** The small pill that shows a value the row is currently set to. */
export const SettingsValue: React.FC<{ children: React.ReactNode }> = ({ children }) => (
  <span className="settings-value">{children}</span>
);
