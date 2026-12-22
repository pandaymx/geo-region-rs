import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { QxgGpxEngine } from '../index';

const ROOT = resolve(import.meta.dir, '../../..');
const WASM_PATH = resolve(ROOT, 'target/wasm32-unknown-unknown/release/qxg_gpx.wasm');
const GPX_FIXTURE = resolve(ROOT, 'crates/qxg-gpx/testdata/qinling_noisy.gpx');
const REF_FIXTURE = resolve(ROOT, 'crates/qxg-gpx/testdata/qinling_reference.geojson');
const KML_FIXTURE = resolve(ROOT, 'crates/qxg-gpx/testdata/qinling_loop.kml');
const DEM_FIXTURE = resolve(ROOT, 'crates/qxg-gpx/testdata/qinling_dem.json');

const wasmBytes = readFileSync(WASM_PATH);
const engine = await QxgGpxEngine.fromBytes(wasmBytes);

describe('qxg-gpx WASM SDK', () => {
  test('exposes version string from linear memory', () => {
    expect(engine.version).toMatch(/^\d+\.\d+\.\d+/);
  });

  test('analyzes noisy Qinling GPX track with spike rejection and Kalman filter', () => {
    const gpx = readFileSync(GPX_FIXTURE, 'utf8');
    const route = engine.analyze(gpx, {
      sport: 'hiking',
      applyKalman: true,
      smoothMethod: 'savitzky_golay',
      hysteresisMeters: 3.0,
    });

    expect(route.sourceFormat).toBe('gpx');
    expect(route.diagnostics.removedInvalid).toBe(1);
    expect(route.diagnostics.removedSpikes).toBe(3);
    expect(route.diagnostics.kalmanApplied).toBe(true);
    expect(route.stats.hasElevation).toBe(true);
    expect(route.stats.hasTimestamps).toBe(true);
    expect(route.stats.totalDistanceMeters).toBeGreaterThan(6500);
    expect(route.stats.totalGainMeters).toBeGreaterThan(750);
    expect(route.climbs.length).toBeGreaterThan(0);
    expect(route.gradeDistribution.length).toBe(6);
    expect(route.waypoints.length).toBe(4);
    expect(route.elevationProfile.length).toBeGreaterThan(20);
  });

  test('runs Kalman filter and Douglas-Peucker simplification', () => {
    const gpx = readFileSync(GPX_FIXTURE, 'utf8');
    const cleaned = engine.kalman(gpx, {
      processNoise: 0.35,
      measurementNoise: 25,
      rejectSpikes: true,
    });
    expect(cleaned.removedInvalid).toBe(1);
    expect(cleaned.removedSpikes).toBe(3);
    expect(cleaned.outputCount).toBe(cleaned.rawCount - 4);

    const refGj = readFileSync(REF_FIXTURE, 'utf8');
    const simplified = engine.simplify(refGj, {
      toleranceMeters: 25,
      preserveExtrema: true,
    });
    expect(simplified.simplifiedCount).toBeLessThan(simplified.originalCount);
    expect(simplified.reductionRatio).toBeGreaterThan(0.2);
  });

  test('snaps noisy track onto reference GeoJSON polyline', () => {
    const gpx = readFileSync(GPX_FIXTURE, 'utf8');
    const refGj = readFileSync(REF_FIXTURE, 'utf8');
    const cleanedGpx = engine.convert(
      JSON.stringify({
        type: 'FeatureCollection',
        features: [
          {
            type: 'Feature',
            properties: { name: 'cleaned' },
            geometry: {
              type: 'LineString',
              coordinates: engine.kalman(gpx).track.points.map((p) => [p.lon, p.lat, p.ele ?? 0]),
            },
          },
        ],
      }),
      'gpx',
    );

    const snapped = engine.snap(cleanedGpx, refGj, 50);
    expect(snapped.snappedCount).toBeGreaterThan(120);
    expect(snapped.avgOffsetMeters).toBeLessThan(20);
  });

  test('extracts Marching Squares contours as GeoJSON from DEM grid', () => {
    const dem = readFileSync(DEM_FIXTURE, 'utf8');
    const fc = engine.contours(dem, 100);
    expect(fc.type).toBe('FeatureCollection');
    expect(fc.properties.lineCount).toBeGreaterThan(5);
    expect(fc.features.length).toBe(fc.properties.lineCount);
    expect(fc.features.some((f) => f.properties.isMajor)).toBe(true);
  });

  test('converts KML to GeoJSON and surfaces clean error messages', () => {
    const kml = readFileSync(KML_FIXTURE, 'utf8');
    const gjText = engine.convert(kml, 'geojson');
    const gj = JSON.parse(gjText);
    expect(gj.type).toBe('FeatureCollection');
    expect(gj.features[0].geometry.type).toBe('LineString');

    expect(() => engine.analyze('<gpx><broken')).toThrow();
  });
});
