import React from "react";
import { Minus, Square, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauriDesktop } from "../lib/bridge";

export const TitleBar: React.FC<React.PropsWithChildren> = ({children}) => {
  const handleDragMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !isTauriDesktop()) return;
    const target = e.target as HTMLElement;
    if (target.closest("button")) return;
    if (e.detail === 2) {
      void handleToggleMaximize();
    } else {
      void getCurrentWindow().startDragging();
    }
  };

  const handleMinimize = () => {
    if (isTauriDesktop()) {
      void getCurrentWindow().minimize();
    }
  };

  const handleToggleMaximize = async () => {
    if (!isTauriDesktop()) return;
    const win = getCurrentWindow();
    if (await win.isFullscreen()) await win.setFullscreen(false);
    else await win.toggleMaximize();
  };

  const handleClose = () => {
    if (isTauriDesktop()) {
      void getCurrentWindow().close();
    }
  };

  return (
    <header
      onMouseDown={handleDragMouseDown}
      className="h-11 shrink-0 w-full bg-bg flex items-center justify-between pl-3.5 pr-1 select-none z-40"
    >
      <span className="launcher-heading pointer-events-none text-sm font-semibold">
        Twilight Launcher
      </span>

      <div className="ml-auto mr-2 flex items-center gap-2">{children}</div>
      {isTauriDesktop() && <div className="flex items-center gap-0.5">
        <button
          type="button"
          aria-label="Minimize window"
          onClick={handleMinimize}
          className="w-8 h-7 rounded-md flex items-center justify-center text-muted hover:text-fg hover:bg-elevated transition-colors"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          aria-label="Maximize window"
          onClick={handleToggleMaximize}
          className="w-8 h-7 rounded-md flex items-center justify-center text-muted hover:text-fg hover:bg-elevated transition-colors"
        >
          <Square className="w-3 h-3" />
        </button>
        <button
          type="button"
          aria-label="Close window"
          onClick={handleClose}
          className="w-8 h-7 rounded-md flex items-center justify-center text-muted hover:text-fg hover:bg-elevated transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>}
    </header>
  );
};
