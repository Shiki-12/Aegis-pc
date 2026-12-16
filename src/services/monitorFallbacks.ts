import type {
  NetworkSnapshot,
  PerformanceSnapshot,
  ProcessesSnapshot,
  StartupServicesSnapshot,
  ThermalSnapshot,
} from "../types/agent";

export function buildBrowserPerformanceFallback(): PerformanceSnapshot {
  return {
    cpuBrand: "Preview x86_64 Processor (Browser Mode)",
    cpuTotalPercent: 21.4,
    cpuPerCore: [24, 18, 31, 14, 22, 19, 26, 17],
    physicalCores: 4,
    logicalCores: 8,
    cpuFrequencyMhz: 3200,
    processCount: 142,
    uptimeSeconds: 18420,
    ramTotalGb: 16.0,
    ramUsedGb: 9.1,
    ramAvailableGb: 6.9,
    ramPercent: 57,
    commitUsedGb: 11.4,
    commitTotalGb: 24.0,
    diskReadMbS: 1.42,
    diskWriteMbS: 0.65,
    disks: [
      {
        mountPoint: "C:\\",
        name: "Windows OS",
        fileSystem: "NTFS",
        kind: "SSD",
        totalGb: 256.0,
        freeGb: 54.2,
        usedPercent: 79,
      },
    ],
    gpus: [
      {
        name: "Integrated / Preview GPU",
        vendor: "WDDM",
        utilizationPercent: 12,
        vramUsedMb: 512,
        vramTotalMb: 4096,
        temperatureC: 48,
        fanPercent: null,
        powerWatts: null,
        driverVersion: "Preview",
        source: "Browser Fallback",
      },
    ],
  };
}

export function buildBrowserProcessesFallback(): ProcessesSnapshot {
  return {
    totalCount: 5,
    appCount: 3,
    backgroundCount: 1,
    windowsCount: 1,
    processes: [
      {
        pid: 4120,
        parentPid: 1120,
        name: "chrome.exe",
        friendlyName: "Google Chrome",
        plainDescription: "Browser web — tiap tab dan ekstensi membuka proses terpisah.",
        groupType: "APP",
        status: "Run",
        cpuPercent: 4.2,
        memoryMb: 842.4,
        diskReadKbps: 120.5,
        diskWriteKbps: 45.2,
        activeConnections: 6,
        exePath: "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
        isProtected: false,
      },
      {
        pid: 8820,
        parentPid: 1120,
        name: "Code.exe",
        friendlyName: "Visual Studio Code",
        plainDescription: "Editor kode dan workspace pengembangan perangkat lunak.",
        groupType: "APP",
        status: "Run",
        cpuPercent: 2.1,
        memoryMb: 615.0,
        diskReadKbps: 32.0,
        diskWriteKbps: 18.0,
        activeConnections: 2,
        exePath: "C:\\Users\\<USER>\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe",
        isProtected: false,
      },
      {
        pid: 9310,
        parentPid: 1120,
        name: "Spotify.exe",
        friendlyName: "Spotify",
        plainDescription: "Pemutar musik streaming (sering menyala otomatis saat startup).",
        groupType: "BACKGROUND",
        status: "Run",
        cpuPercent: 0.9,
        memoryMb: 380.2,
        diskReadKbps: 4.0,
        diskWriteKbps: 1.2,
        activeConnections: 3,
        exePath: "C:\\Users\\<USER>\\AppData\\Roaming\\Spotify\\Spotify.exe",
        isProtected: false,
      },
      {
        pid: 1120,
        parentPid: 620,
        name: "explorer.exe",
        friendlyName: "Windows Explorer",
        plainDescription: "Antarmuka Desktop, Taskbar, dan pengelola berkas Windows (Protected).",
        groupType: "WINDOWS",
        status: "Run",
        cpuPercent: 0.4,
        memoryMb: 188.5,
        diskReadKbps: 0,
        diskWriteKbps: 0,
        activeConnections: 0,
        exePath: "C:\\Windows\\explorer.exe",
        isProtected: true,
      },
    ],
  };
}

export function buildBrowserNetworkFallback(): NetworkSnapshot {
  return {
    totalDownloadBps: 185_000,
    totalUploadBps: 24_500,
    totalReceivedBytes: 1_240_000_000,
    totalTransmittedBytes: 310_000_000,
    adapters: [
      {
        name: "Wi-Fi",
        ipv4List: ["192.168.1.24"],
        macAddress: "00:1A:2B:3C:4D:5E",
        downloadBps: 185_000,
        uploadBps: 24_500,
        totalReceivedBytes: 1_240_000_000,
        totalTransmittedBytes: 310_000_000,
        isActive: true,
      },
    ],
    connections: [
      {
        pid: 4120,
        processName: "chrome.exe",
        protocol: "TCP",
        localAddr: "192.168.1.24",
        localPort: 54120,
        remoteAddr: "142.250.190.78",
        remotePort: 443,
        state: "ESTABLISHED",
        serviceHint: "HTTPS (Web Terenkripsi)",
      },
      {
        pid: 8820,
        processName: "Code.exe",
        protocol: "TCP",
        localAddr: "127.0.0.1",
        localPort: 5173,
        remoteAddr: "0.0.0.0",
        remotePort: 0,
        state: "LISTEN",
        serviceHint: "Server Pengembangan Lokal",
      },
    ],
    establishedCount: 1,
    listeningCount: 1,
  };
}

export function buildBrowserThermalFallback(): ThermalSnapshot {
  return {
    sensors: [
      {
        id: "preview-gpu",
        label: "Preview GPU Sensor",
        category: "GPU",
        valueC: 48.0,
        maxSafeC: 88.0,
        status: "NORMAL",
        source: "Browser Fallback",
        unit: "°C",
      },
    ],
    cpuTempC: null,
    gpuTempC: 48.0,
    diskTempC: null,
    isAdmin: false,
    adminRecommendedReason:
      "Jalankan di Tauri Desktop Windows (mode Administrator untuk ACPI & SMART) untuk membaca sensor perangkat keras nyata.",
    hardwareBridgeHint: null,
    power: {
      isOnBattery: false,
      hasBattery: true,
      batteryPercent: 86,
      powerPlanName: "Balanced",
    },
  };
}

export function buildBrowserStartupServicesFallback(): StartupServicesSnapshot {
  return {
    isAdmin: false,
    enabledStartupCount: 2,
    runningServicesCount: 2,
    startupApps: [
      {
        id: "hkcu:Spotify",
        name: "Spotify",
        command: "C:\\Users\\<USER>\\AppData\\Roaming\\Spotify\\Spotify.exe --autostart",
        location: "HKCU Run",
        enabled: true,
        impactHint: "High",
        canToggle: true,
      },
      {
        id: "hkcu:OneDrive",
        name: "OneDrive",
        command: "C:\\Users\\<USER>\\AppData\\Local\\Microsoft\\OneDrive\\OneDrive.exe /background",
        location: "HKCU Run",
        enabled: true,
        impactHint: "Medium",
        canToggle: true,
      },
    ],
    services: [
      {
        serviceName: "Spooler",
        displayName: "Print Spooler",
        status: "RUNNING",
        startType: "Automatic",
        pid: 3120,
        isProtected: false,
        plainPurpose: "Mengelola antrean pencetakan printer dan PDF.",
      },
      {
        serviceName: "WinDefend",
        displayName: "Microsoft Defender Antivirus Service",
        status: "RUNNING",
        startType: "Automatic",
        pid: 2410,
        isProtected: true,
        plainPurpose: "Layanan perlindungan antivirus bawaan Microsoft Defender.",
      },
    ],
  };
}
