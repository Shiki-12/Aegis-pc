import { useEffect, useState } from "react";
import {
  getPerformanceQuality,
  subscribePerformanceQuality,
  type PerformanceQualityState,
} from "../utils/performancePrefs";

export function usePerformanceQuality(): PerformanceQualityState {
  const [state, setState] = useState<PerformanceQualityState>(() => getPerformanceQuality());
  useEffect(() => subscribePerformanceQuality(setState), []);
  return state;
}
