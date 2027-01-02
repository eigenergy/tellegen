/** A made-up feeder with a day of five-minute loads and rooftop solar, as an
 * OpenDSS folder: a main script, its network, its loads and its profiles. */
const STREETS = 3;
const HOUSES = 8;

const shape = (at: (hour: number) => number) =>
	Array.from({ length: 288 }, (_, k) => at((k + 1) / 12).toFixed(4)).join('\n');
const bump = (hour: number, centre: number, width: number) =>
	Math.exp(-(((hour - centre) / width) ** 2));

export function timeFeeder(): Record<string, string> {
	const network = [
		'new linecode.mv nphases=3 r1=0.25 x1=0.35 r0=0.5 x0=1.2 c1=0 c0=0 units=km',
		'new linecode.lv nphases=4 r1=0.32 x1=0.08 r0=0.9 x0=0.3 c1=0 c0=0 units=km'
	];
	const loads: string[] = [];
	const places = ['sourcebus, 4.9000, 52.3000'];
	for (let s = 1; s <= STREETS; s++) {
		const from = s === 1 ? 'sourcebus' : `mv${s - 1}`;
		const lat = 52.3 + 0.004 * s;
		network.push(
			`new line.mv${s} bus1=${from}.1.2.3 bus2=mv${s}.1.2.3 linecode=mv length=0.5 units=km`,
			`new transformer.t${s} phases=3 windings=2 buses=(mv${s}.1.2.3, s${s}n0.1.2.3.4) conns=(delta, wye) kvs=(11, 0.4) kvas=(250, 250) xhl=4 %rs=(0.6, 0.6)`,
			`new reactor.g${s} phases=1 bus1=s${s}n0.4 bus2=s${s}n0.0 r=1 x=0`
		);
		places.push(`mv${s}, 4.9000, ${lat}`, `s${s}n0, 4.9008, ${lat}`);
		for (let h = 1; h <= HOUSES; h++) {
			const phase = (h % 3) + 1;
			const bus = `s${s}n${h}`;
			network.push(
				`new line.s${s}l${h} bus1=s${s}n${h - 1}.1.2.3.4 bus2=${bus}.1.2.3.4 linecode=lv length=0.045 units=km`
			);
			loads.push(
				`new load.home${s}_${h} bus1=${bus}.${phase}.4 phases=1 kv=0.23094 kw=${5 + s + (h % 2)} pf=0.97 model=1 vminpu=0.7 vmaxpu=1.3 daily=home`,
				`new load.roof${s}_${h} bus1=${bus}.${phase}.4 phases=1 kv=0.23094 kw=-6 pf=1 model=1 vminpu=0.7 vmaxpu=1.3 daily=sun`
			);
			places.push(`${bus}, ${(4.9008 + 0.0009 * h).toFixed(4)}, ${lat + (h % 2) * 0.0003}`);
		}
	}
	return {
		'feeder/Master.dss': [
			'clear',
			'new circuit.harbour basekv=11 pu=1.01 phases=3 bus1=sourcebus mvasc3=200 mvasc1=200',
			'redirect profiles/Shapes.dss',
			'redirect Network.dss',
			'redirect Loads.dss',
			'set voltagebases=[11, 0.4]',
			'calcvoltagebases',
			'buscoords Coords.csv',
			'set controlmode=off',
			'set mode=daily stepsize=5m number=288',
			'solve'
		].join('\n'),
		'feeder/Network.dss': network.join('\n'),
		'feeder/Loads.dss': loads.join('\n'),
		'feeder/Coords.csv': places.join('\n'),
		'feeder/profiles/Shapes.dss': [
			'new loadshape.home npts=288 minterval=5 mult=(file=home.csv)',
			'new loadshape.sun npts=288 minterval=5 mult=(file=sun.csv)'
		].join('\n'),
		'feeder/profiles/home.csv': shape(
			(h) => 0.14 + 0.35 * bump(h, 7.5, 1.3) + 0.75 * bump(h, 18.7, 2.1)
		),
		'feeder/profiles/sun.csv': shape((h) =>
			h > 6 && h < 20 ? Math.max(0, Math.sin((Math.PI * (h - 6)) / 14)) ** 1.5 : 0
		)
	};
}
