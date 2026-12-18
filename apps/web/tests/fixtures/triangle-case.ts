/** Three-bus triangles for contingency checks. Each is small enough to work
 * by hand, so a spec can state the flows a study must report. */

const head = (name: string) => `function mpc = ${name}
mpc.version = '2';
mpc.baseMVA = 100;`;

const cost = `mpc.gencost = [
 2 0 0 3 0.02 10 0;
 2 0 0 3 0.04 12 0;
];
`;

/**
 * A lossless triangle of equal reactances. Bus 2 generates 100 MW and bus 3
 * draws it, so the base case sends 66.667 MW down branch 3 (2 to 3) and 33.333
 * MW round by bus 1. With branch 1 (1 to 2) out, branch 3 has all 100 MW and
 * branch 2 none. Each branch has `rateA` as rating A, then 140 and 180.
 */
export const triangleDc = (rateA: number) => `${head('triangle')}
mpc.bus = [
 1 3 0   0 0 0 1 1 0 230 1 1.1 0.9;
 2 2 0   0 0 0 1 1 0 230 1 1.1 0.9;
 3 1 100 0 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 0   0 100 -100 1 100 1 300 0;
 2 100 0 100 -100 1 100 1 300 0;
];
mpc.branch = [
 1 2 0 0.1 0 ${rateA} 140 180 0 0 1 -360 360;
 1 3 0 0.1 0 ${rateA} 140 180 0 0 1 -360 360;
 2 3 0 0.1 0 ${rateA} 140 180 0 0 1 -360 360;
];
${cost}`;

/**
 * A triangle with resistance and line charging, so the two terminals of a
 * branch differ. Bus 1 generates and bus 3 draws 100 MW and 80 MVAr. With
 * branch 1 out, the third branch is measured at its more loaded terminal.
 * `reversed` writes that branch from bus 3 to bus 2, which swaps its terminals
 * and must leave its loading where it was.
 */
export const triangleAc = (reversed = false) => `${head('triangle')}
mpc.bus = [
 1 3 0   0  0 0 1 1 0 230 1 1.1 0.9;
 2 2 0   0  0 0 1 1 0 230 1 1.1 0.9;
 3 1 100 80 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 100 0 100 -100 1 100 1 300 0;
 2 0   0 100 -100 1 100 1 300 0;
];
mpc.branch = [
 1 2 0    0.1 0   120 140 160 0 0 1 -360 360;
 1 3 0.04 0.1 0.1 120 140 160 0 0 1 -360 360;
 ${reversed ? '3 2' : '2 3'} 0.04 0.1 0.5 120 140 160 0 0 1 -360 360;
];
${cost}`;

/** Bus 1 at the west corner, bus 3 at the east and bus 2 above the middle. */
export const TRIANGLE_COORDS = `bus_i,lat,lon
1,34.0,-81.1
2,34.1,-81.0
3,34.0,-80.9
`;
