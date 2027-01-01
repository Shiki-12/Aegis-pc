export function joinCodeDigits(raw: string): string {
  return raw.replace(/\D/g, "");
}

export function isAcceptedJoinCode(raw: string): boolean {
  return joinCodeDigits(raw).length === 12;
}

export function formatJoinCode(raw: string | null | undefined): string {
  const digits = joinCodeDigits(raw ?? "");
  if (digits.length === 12) {
    return `${digits.slice(0, 4)}-${digits.slice(4, 8)}-${digits.slice(8, 12)}`;
  }
  return digits || "------------";
}

export function previewJoinCode(): string {
  const n = Math.floor(100_000_000_000 + Math.random() * 900_000_000_000);
  return String(n);
}
