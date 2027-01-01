import type { AccountStatus, PlatformCapabilities, PlatformInfo, PrivilegeStatus } from "../types/agent";

export const PREVIEW_CAPABILITIES: PlatformCapabilities = {
  nativeMica: false,
  systemServices: false,
  winget: false,
  windowsRestorePoints: false,
  powershellDiagnostics: false,
  ramTrim: false,
  xdgAutostart: true,
  taskManagerStartup: false,
  credentialStorage: false,
  globalHotkeys: false,
  notifications: false,
  tray: false,
  crashDiagnostics: false,
  hardwareDiagnostics: false,
  packageManager: false,
  powerProfiles: false,
  packageMutations: false,
  powerProfileMutations: false,
  hardwareMutations: false,
  cacheCleanup: false,
  credentialStorageMessage: "Preview Mode: secure credential storage is unavailable in the browser.",
};

export const PREVIEW_PLATFORM: PlatformInfo = {
  platform: "preview",
  osVersion: "Preview Environment",
  kernelVersion: "",
  distro: "",
  sessionType: "browser",
  desktopEnvironment: "",
  elevationMethod: "none",
  capabilities: PREVIEW_CAPABILITIES,
};

export function resolvePlatformInfo(privilege?: PrivilegeStatus | null): PlatformInfo {
  if (privilege?.platformInfo) {
    return privilege.platformInfo;
  }
  if (privilege?.platform || privilege?.capabilities) {
    return {
      ...PREVIEW_PLATFORM,
      platform: privilege.platform ?? PREVIEW_PLATFORM.platform,
      osVersion: privilege.osVersion || PREVIEW_PLATFORM.osVersion,
      distro: privilege.distro ?? "",
      sessionType: privilege.sessionType ?? PREVIEW_PLATFORM.sessionType,
      elevationMethod: privilege.elevationMethod ?? PREVIEW_PLATFORM.elevationMethod,
      capabilities: privilege.capabilities ?? PREVIEW_CAPABILITIES,
    };
  }
  return PREVIEW_PLATFORM;
}

export function resolveCapabilities(privilege?: PrivilegeStatus | null): PlatformCapabilities {
  return resolvePlatformInfo(privilege).capabilities;
}

export function supportsUacElevation(platform: PlatformInfo): boolean {
  return platform.elevationMethod === "uac";
}

export function isWindowsPlatform(platform: PlatformInfo): boolean {
  return platform.platform === "windows";
}

export function isLinuxPlatform(platform: PlatformInfo): boolean {
  return platform.platform === "linux";
}

/** Linux helper-backed mutations are available without treating the GUI as root. */
export function linuxHelperReady(platform: PlatformInfo): boolean {
  return (
    isLinuxPlatform(platform) &&
    (platform.capabilities.systemServices || platform.capabilities.powerProfileMutations)
  );
}

export function supportsCredentialStorage(
  capabilities: PlatformCapabilities,
  account?: AccountStatus | null,
): boolean {
  if (account?.credentialStorageSupported === false) return false;
  return capabilities.credentialStorage;
}

export function platformDisplayName(platform: PlatformInfo): string {
  if (isWindowsPlatform(platform)) return "Windows";
  if (isLinuxPlatform(platform)) return platform.distro || "Linux";
  return platform.osVersion || platform.platform;
}
