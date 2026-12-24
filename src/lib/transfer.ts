// Estimate only within the current operation, using actual transferred bytes.
export function transferRate() {
  let start = performance.now();

  return (done: number, total: number) => {
    if (!done) { start = performance.now(); return ""; }
    const seconds = (performance.now() - start) / 1000;
    if (seconds < 0.7 || done <= 0 || (total && done >= total)) return "";
    const speed = done / seconds;
    const left = Math.ceil((total - done) / speed);
    const rate = speed < 1048576 ? Math.ceil(speed / 1024) + " KiB/s" : (speed / 1048576).toFixed(1) + " MiB/s";
    return " · " + rate + (total ? " · ~" + (left < 60 ? left + "s" : Math.ceil(left / 60) + " min") + " left" : "");
  };
}
