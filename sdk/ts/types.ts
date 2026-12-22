/**
 * TypeScript schema for the pure-Rust `qxg-gpx` WebAssembly kernel (`geo-region-rs`).
 */

export type SportType = 'road_cycling' | 'mtb' | 'hiking' | 'trail_running';

export type TrackSourceFormat = 'gpx' | 'kml' | 'geojson';

export type WaypointKind =
  | 'meetup'
  | 'supply'
  | 'water'
  | 'summit'
  | 'viewpoint'
  | 'caution'
  | 'camp';

export type ClimbCategory = 'HC' | 'Cat 1' | 'Cat 2' | 'Cat 3' | 'Cat 4';

export type ElevationSmoothMethod = 'none' | 'moving_average' | 'savitzky_golay';

export interface RawTrackPoint {
  lat: number;
  lon: number;
  ele?: number;
  time?: number;
  hr?: number;
  cad?: number;
  power?: number;
}

export interface RawWaypoint {
  lat: number;
  lon: number;
  ele?: number;
  name: string;
  desc?: string;
  kind?: WaypointKind;
}

export interface RawTrack {
  name: string;
  desc?: string;
  sport: SportType;
  sourceFormat: TrackSourceFormat;
  points: RawTrackPoint[];
  waypoints: RawWaypoint[];
}

export interface AnalyzedPoint {
  index: number;
  lat: number;
  lon: number;
  ele: number;
  rawEle: number;
  distMeters: number;
  segDistMeters: number;
  grade: number;
  speedKmh?: number;
  elapsedSec?: number;
  time?: number;
  hr?: number;
  cad?: number;
  power?: number;
}

export interface ClimbSegment {
  id: string;
  name: string;
  category: ClimbCategory;
  startIndex: number;
  endIndex: number;
  startDistMeters: number;
  endDistMeters: number;
  lengthMeters: number;
  gainMeters: number;
  avgGrade: number;
  maxGrade: number;
  startEle: number;
  endEle: number;
  score: number;
  fietsScore: number;
}

export interface GradeSegment {
  bucketId: string;
  label: string;
  startIndex: number;
  endIndex: number;
  startDistMeters: number;
  endDistMeters: number;
  lengthMeters: number;
  eleDeltaMeters: number;
  avgGrade: number;
}

export interface GradeBucketStat {
  id: string;
  label: string;
  rangeLabel: string;
  distMeters: number;
  ratioPct: number;
  color: string;
}

export interface ElevationProfileSample {
  distMeters: number;
  ele: number;
  rawEle: number;
  grade: number;
}

export interface Waypoint {
  id: string;
  name: string;
  note: string;
  kind: WaypointKind;
  lat: number;
  lon: number;
  ele: number;
  distMeters: number;
  pointIndex: number;
}

export interface RouteBounds {
  minLat: number;
  maxLat: number;
  minLon: number;
  maxLon: number;
}

export interface RouteStats {
  totalDistanceMeters: number;
  totalGainMeters: number;
  totalLossMeters: number;
  minEle: number;
  maxEle: number;
  avgGradePositive: number;
  maxGrade: number;
  minGrade: number;
  elapsedSec: number;
  movingSec: number;
  avgSpeedKmh: number;
  avgPaceMinPerKm: number;
  avgHr?: number;
  maxHr?: number;
  difficultyStars: number;
  difficultyLabel: string;
  hasElevation: boolean;
  hasTimestamps: boolean;
  hasHeartRate: boolean;
  estimatedTime: boolean;
}

export interface RouteMeta {
  title: string;
  subtitle: string;
  sport: SportType;
  dateText: string;
  author: string;
  tags: string[];
}

export interface FilterDiagnostics {
  rawPointCount: number;
  removedInvalid: number;
  removedSpikes: number;
  kalmanApplied: boolean;
  smoothMethod: string;
  simplifiedFrom?: number;
  outputPointCount: number;
}

export interface AnalyzedRoute {
  id: string;
  sourceFormat: TrackSourceFormat;
  meta: RouteMeta;
  points: AnalyzedPoint[];
  waypoints: Waypoint[];
  climbs: ClimbSegment[];
  gradeSegments: GradeSegment[];
  gradeDistribution: GradeBucketStat[];
  elevationProfile: ElevationProfileSample[];
  stats: RouteStats;
  bounds: RouteBounds;
  diagnostics: FilterDiagnostics;
}

export interface AnalyzeOptions {
  format?: TrackSourceFormat;
  sport?: SportType;
  rejectSpikes?: boolean;
  applyKalman?: boolean;
  processNoise?: number;
  measurementNoise?: number;
  smoothMethod?: ElevationSmoothMethod;
  hysteresisMeters?: number;
  sgWindowSize?: number;
  simplifyToleranceMeters?: number;
  maxProfileSamples?: number;
}

export interface SimplifyOptions {
  toleranceMeters?: number;
  preserveExtrema?: boolean;
  extremaProminenceMeters?: number;
  format?: TrackSourceFormat;
}

export interface SimplifyResult {
  originalCount: number;
  simplifiedCount: number;
  reductionRatio: number;
  track: RawTrack;
}

export interface KalmanOptions {
  processNoise?: number;
  measurementNoise?: number;
  filterElevation?: boolean;
  rejectSpikes?: boolean;
  maxSpeedMps?: number;
  format?: TrackSourceFormat;
}

export interface KalmanResult {
  rawCount: number;
  removedInvalid: number;
  removedSpikes: number;
  outputCount: number;
  track: RawTrack;
}

export interface SnapResult {
  snappedCount: number;
  unmatchedCount: number;
  avgOffsetMeters: number;
  maxOffsetMeters: number;
  track: RawTrack;
}

export interface ElevationGridInput {
  name?: string;
  minLat: number;
  maxLat: number;
  minLon: number;
  maxLon: number;
  rows: number;
  cols: number;
  values: number[] | number[][];
}

export interface ContourFeature {
  type: 'Feature';
  properties: {
    elevation: number;
    level: number;
    isMajor: boolean;
  };
  geometry: {
    type: 'LineString';
    coordinates: Array<[number, number]>;
  };
}

export interface ContourFeatureCollection {
  type: 'FeatureCollection';
  properties: {
    name: string;
    intervalMeters: number;
    minEle: number;
    maxEle: number;
    lineCount: number;
  };
  features: ContourFeature[];
}
