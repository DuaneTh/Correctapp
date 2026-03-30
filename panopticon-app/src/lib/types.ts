export interface MonitorInfo {
  left: number;
  top: number;
  width: number;
  height: number;
  primary: boolean;
  device: string;
}

export interface DisplayInfo {
  mode: string;
  monitor_count: number;
  monitors: MonitorInfo[];
  raw_topology: number | null;
}

export interface ForbiddenProcess {
  name: string;
  category: string;
  pid: number;
}

export interface ProcessScanResult {
  forbidden_processes: ForbiddenProcess[];
  vm_detected: boolean;
  vm_type: string | null;
  rdp_session: boolean;
}
