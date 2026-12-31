import type { LearnNoteSource } from '../types.js';

// Synthetic grid generation as crates/tellegen-synth computes it, stage by stage
// (`session.rs`): demand from `size_demand` in `context.rs`, the bus counts of
// `density_bus_count`, `demand_bus_count` and `hierarchical_bus_count`, siting in `site.rs`
// and `weighted_blue_noise_points` in `geom/bluenoise.rs`, loads in `electrical/loads.rs`
// and `demand_partition` in `places.rs`, corridors in `build_topology` (`topology.rs`), line
// and transformer data in `electrical/params.rs` and `electrical/branches.rs`, units in
// `electrical/generators.rs`, links in `plan_links` (`synchronous.rs`), the corridor plan in
// `electrical/planning.rs`, reactive support in `electrical/reactive.rs`, the checks in
// `validate.rs`, the capacitor removal of `Generator::run_ac` in `session.rs` with
// `remove_capacitors_above` in `electrical/reactive.rs` and `voltage_out_of_band_warning` in
// `validate.rs`, calibration in `calibrate.rs` with the targets of
// `CalibrationTargets::published` in `request.rs`, and the streams in `rng.rs`.
const note: LearnNoteSource = {
	id: 'synth',
	title: 'Synthetic grid generation',
	summary:
		'A region and a seed become a transmission network in stages: demand, buses, corridors, equipment and a circuit plan, then a DC OPF, a calibration and an AC power flow that check it.',
	sections: [
		{
			heading: 'Peak demand',
			text: 'A country’s peak is its yearly demand {E} as an average load times the peak factor {kappa}. A region takes the part its listed places explain ({e} of the people) by its share {h} of them and the rest by its share {a} of the area, at most {h}; each place {n} then takes its population’s part.',
			equations: [
				String.raw`\sym{Pnat}{\bar P_c} = \frac{\sym{E}{E_c} \cdot 10^{6}}{8760}\,\sym{kappa}{\kappa}`,
				String.raw`\sym{Pc}{P_c} = \sym{Pnat}{\bar P_c}\Bigl(\sym{e}{e}\,\sym{h}{h} + (1 - \sym{e}{e})\min\bigl(\sym{h}{h},\ \tfrac{\sym{a}{a}}{0.95}\bigr)\Bigr)`,
				String.raw`\sym{dp}{d_p} = \sym{Pc}{P_c}\,\frac{\sym{n}{n_p}}{\sum_{q \in c} \sym{n}{n_q}}`
			]
		},
		{
			heading: 'Other demand bases',
			text: 'A place in a US state takes its state’s peak {Ps} by population over all the state’s listed places. A country with no demand entry uses the world average per person, and a request may state the demand per person {dbar} or the total instead.',
			equations: [
				String.raw`\sym{dp}{d_p} = \sym{Ps}{P_s}\,\frac{\sym{n}{n_p}}{\sum_{q \in s} \sym{n}{n_q}}`,
				String.raw`\sym{dp}{d_p} = \sym{n}{n_p}\,\sym{dbar}{\bar d}\,\sym{kappa}{\kappa} / 1000`
			]
		},
		{
			heading: 'Bus count',
			text: 'Unless the request states it, the count grows with the square root of the area {A} from the density base {b}, then moves into the range that keeps peak load per bus between 30 and 150 MW. The count stops at 3,000.',
			equations: [
				String.raw`\begin{aligned} \sym{NA}{N_A} &= \operatorname{clamp}\bigl(\operatorname{round}(\sym{b}{b}\,g),\ 14,\ 400\bigr) \\ g &= \operatorname{clamp}\Bigl(\tfrac{1}{2.5}\sqrt{\max(\sym{A}{A}, 100)/10^4},\ 0.8,\ 4\Bigr) \end{aligned}`,
				String.raw`\begin{aligned} \sym{N}{N} &= \min\bigl(\max(\sym{NA}{N_A}, \underline N),\ \max(\overline N, \underline N)\bigr) \\ \underline N &= \lceil \sym{P}{P}/150 \rceil, \quad \overline N = \max\bigl(\lfloor \sym{P}{P}/30 \rfloor, 14\bigr) \end{aligned}`
			]
		},
		{
			heading: 'Siting',
			text: 'The {Na} most populous places become buses; in the transmission design only places of 50,000 people or more count, unless the region has none. The rest are drawn uniformly over the region and kept with probability {rho}, which follows the population surface {D}, unless a bus already lies within {sep}.',
			equations: [
				String.raw`\sym{Na}{N_a} = \min\bigl(\#\text{places},\ \lceil \sym{N}{N}/4 \rceil\bigr)`,
				String.raw`\begin{aligned} \sym{D}{D}(x) &= \textstyle\sum_p \sym{n}{n_p}\, e^{-d_{xp}^2 / (2 \cdot 24^2)} \\ \sym{rho}{\rho}(x) &= 0.005 + 0.995\,\bigl(\sym{D}{D}(x) / \max \sym{D}{D}\bigr)^{0.75} \end{aligned}`,
				String.raw`\sym{sep}{\delta} = \tfrac{1}{2}\sqrt{\sym{A}{A}\,\overline{\sym{rho}{\rho}} / \sym{N}{N}}`
			]
		},
		{
			heading: 'Voltage tiers',
			text: 'Buses take the region’s voltage ladder (its dominant country’s or subdivision’s, unless the request states levels), and their place in siting order {rank} sets the tier {t}. Places come first in that order, so the most populous places sit at the top level.',
			equations: [
				String.raw`\sym{t}{t_i} = \begin{cases} 0 & \sym{rank}{\mathrm{rank}_i} < 0.12 \\ 1 & \sym{rank}{\mathrm{rank}_i} < 0.40 \\ \text{lowest} & \text{otherwise} \end{cases} \qquad \sym{rank}{\mathrm{rank}_i} = \frac{i}{\sym{N}{N} - 1}`
			]
		},
		{
			heading: 'Loads',
			text: 'Each place’s demand {dp} is shared among the buses within {R} by the weight 1/(1 + distance in km), or goes to its nearest bus when none is that close. In the transmission design, no bus keeps more than the top level’s cap {cap}: the excess moves to the nearest buses on its island with room, and a bus whose load exceeds its own level’s cap moves up a tier.',
			equations: [
				String.raw`\sym{w}{w_b} = \sum_p \sym{dp}{d_p}\,\frac{1/(1 + d_{pb})}{\sum_{b' :\, d_{pb'} \le \sym{R}{R}} 1/(1 + d_{pb'})}`,
				String.raw`\sym{R}{R} = \max\Bigl(25,\ 0.75\sqrt{\sym{A}{A}/\sym{N}{N}}\Bigr)`,
				String.raw`\begin{aligned} \tilde w_b &= \max\bigl(\sym{w}{w_b},\ \tfrac14 \operatorname{med}_{w > 0} w\bigr)\,(0.9 + 0.2\,\sym{u}{u_b}) \\ \sym{pd}{p^d_b} &= \sym{P}{P}\,\tilde w_b \big/ \textstyle\sum \tilde w, \qquad \sym{qd}{q^d_b} = \sym{pd}{p^d_b}\tan\sym{phi}{\varphi} \end{aligned}`
			]
		},
		{
			heading: 'Corridors',
			text: 'On each island, a minimum spanning tree of the Delaunay triangulation joins every bus, a spanning tree joins the top-level buses, and Gabriel edges follow shortest first until there are {Ec}. Gabriel edges and loops skip a bus with 8 corridors, and up to {MI} loops join top-level buses to one of their three nearest top-level neighbours.',
			equations: [
				String.raw`\begin{aligned} \sym{Ec}{|E_I|} &= \operatorname{round}\bigl(\min(\sym{beta}{\beta}, 1.55)\,\sym{nI}{n_I}\bigr) \\ \sym{MI}{M_I} &= \operatorname{clamp}\bigl(\operatorname{round}(0.05\,\sym{nI}{n_I}),\ 2,\ 6\bigr) \end{aligned}`,
				String.raw`\sym{len}{\ell_k} = \max\bigl(d_{\mathrm{hav}}(i, j),\ 3\ \text{km}\bigr), \qquad \sym{nk}{n_k} = 1`
			]
		},
		{
			heading: 'Line impedance',
			text: 'A line takes the per-kilometre values {rp}, {xp} and {bp} of the conductor class nearest its voltage {V} on a log scale, one of seven from 69 to 765 kV. Resistance and reactance carry a seeded factor {spr} of width {sig}.',
			equations: [
				String.raw`\sym{r}{r_k} = \frac{\sym{rp}{r'}\,\sym{len}{\ell_k}\,\sym{spr}{s_k}}{\sym{Zb}{Z_b}}, \qquad \sym{x}{x_k} = \frac{\sym{xp}{x'}\,\sym{len}{\ell_k}\,\sym{spr}{s_k}}{\sym{Zb}{Z_b}}`,
				String.raw`\sym{bsh}{b^{\mathrm{sh}}_k} = \sym{bp}{b'} \cdot 10^{-6}\,\sym{len}{\ell_k}\,\sym{Zb}{Z_b}, \qquad \sym{Zb}{Z_b} = \sym{V}{V}^2 / 100`,
				String.raw`\sym{spr}{s_k} = e^{\sym{sig}{\sigma} \operatorname{clip}(z_k,\ \pm 3)}, \qquad z_k \sim \mathcal N(0, 1)`
			]
		},
		{
			heading: 'Line ratings',
			text: 'A circuit’s rating {sbar} is the lesser of the class’s thermal limit {Sth} and its surge impedance loading {SIL} times the loadability {m}, each scaled to the line’s voltage by {nu}, less a seeded 0 to 5%. Between 80 and 965 km {m} runs linearly in log length through 3, 2, 1.35, 1, 0.85 and 0.6 at 80, 160, 320, 480, 640 and 965 km.',
			equations: [
				String.raw`\sym{sbar}{\bar s_k} = \min\bigl(\sym{Sth}{S_{\mathrm{th}}}\,\sym{nu}{\nu},\ \sym{SIL}{\mathrm{SIL}}\,\sym{nu}{\nu}^2\,\sym{m}{m}(\sym{len}{\ell_k})\bigr)\,(0.95 + 0.05\,\sym{u}{u_k})`,
				String.raw`\sym{m}{m}(\ell) = \begin{cases} 240/\ell & \ell \le 80 \\ \max\bigl(0.6\sqrt{965/\ell},\ 0.4\bigr) & \ell > 965 \end{cases}`,
				String.raw`\bar s^{B}_k = 1.1\,\sym{sbar}{\bar s_k}, \qquad \bar s^{C}_k = 1.2\,\sym{sbar}{\bar s_k}`
			]
		},
		{
			heading: 'Transformers',
			text: 'A corridor between two levels carries its line at the higher voltage and a step-down transformer {ST} at the lower bus, sized for that bus’s larger of load and generation with 20% headroom and shared over its {kT} transformer corridors. Its impedance {zT} on its own base and its {XR} rise with size, and the circuit takes the lesser of the transformer’s and the line’s rating.',
			equations: [
				String.raw`\sym{ST}{S_T} = \max\Bigl(100,\ \frac{1.2\,\max(\sym{pd}{p^d_i},\ \sym{pgi}{\bar p^g_i})}{\sym{kT}{k_i}}\Bigr)`,
				String.raw`\bigl|r^T + j\,x^T\bigr| = \sym{zT}{z_T}\,\frac{100}{\sym{ST}{S_T}}, \qquad \frac{x^T}{r^T} = \sym{XR}{(X/R)_T}`,
				String.raw`\begin{aligned} \sym{r}{r_k} + j\,\sym{x}{x_k} &= r^{\mathrm{line}}_k + r^T + j\,\bigl(x^{\mathrm{line}}_k + x^T\bigr) \\ \sym{sbar}{\bar s_k} &= \min\bigl(\sym{ST}{S_T},\ \bar s^{\mathrm{line}}_k\bigr)\,(0.95 + 0.05\,\sym{u}{u_k}) \end{aligned}`
			]
		},
		{
			heading: 'Generator sites',
			text: 'Unless the request states a count, 16% of the buses host generators, shared among islands by load, and a bus ranks by its corridors {deg}, its load and its voltage. Each unit draws a fuel with weight {wf}, so the expected nameplate shares follow the mix {pi}, and a size from that fuel’s bounded log-normal {muf}.',
			equations: [
				String.raw`\sym{Ng}{N_g} = \operatorname{clamp}\bigl(\operatorname{round}(0.16\,\sym{N}{N}),\ \min(3, \sym{N}{N}),\ \sym{N}{N}\bigr)`,
				String.raw`\mathrm{score}_i = \frac{\sym{deg}{\deg_i}}{\max \deg} + 0.6\,\frac{\sym{pd}{p^d_i}}{\max p^d} + 0.2\,\frac{\sym{V}{V_i}}{\max V}`,
				String.raw`\sym{wf}{w_f} = \frac{\sym{pi}{\pi_f}}{e^{\sym{muf}{\mu_f} + \sym{muf}{\sigma_f}^2/2}}, \qquad \mathrm{size} = e^{\sym{muf}{\mu_f} + \sym{muf}{\sigma_f} \operatorname{clip}(z,\ \pm 3)}`
			]
		},
		{
			heading: 'Capacity',
			text: 'Each island’s nameplate {GI} covers its load {LI} with the reserve margin {rm} after the firm credit {cbar} of the mix. Units fall into adequacy areas of about 10 GW by load-weighted k-means, each area’s target {Ga} goes to its units by drawn size under the bus caps {gcap}, and an area whose units all reach their caps grows onto its next ranked bus.',
			equations: [
				String.raw`\begin{aligned} \sym{GI}{G_I} &= (1 + \sym{rm}{\gamma})\,\sym{LI}{L_I} / \sym{cbar}{\bar c} \\ \sym{cbar}{\bar c} &= \operatorname{clamp}\bigl(\textstyle\sum_f \sym{pi}{\pi_f}\,\sym{cf}{c_f},\ 0.05,\ 1\bigr) \end{aligned}`,
				String.raw`\sym{Ga}{G_a} = \sym{GI}{G_I}\,\frac{\sym{omega}{\omega_a}}{\sum_{a'} \sym{omega}{\omega_{a'}}}, \qquad \sym{omega}{\omega_a} = \max(L_a,\ 0.05\,\bar L)`,
				String.raw`\#\text{areas} = \operatorname{clamp}\bigl(\operatorname{round}(\sym{LI}{L_I} / 10^4),\ 1,\ \#\text{units}\bigr)`
			]
		},
		{
			heading: 'Units and costs',
			text: 'Each unit has a nameplate {pmax} of at least 5 MW, no minimum output, reactive limits {qlim}, a voltage setpoint of 1.02 pu and a quadratic cost {cost}. The island’s largest unit is its reference.',
			equations: [
				String.raw`\begin{aligned} \sym{pmax}{\bar p_j} &= \max(\mathrm{size}_j,\ 5) \\ \sym{qlim}{\bar q_j} &= 0.55\,\sym{pmax}{\bar p_j}, \qquad \sym{qlim}{\underline q_j} = -0.45\,\sym{pmax}{\bar p_j} \end{aligned}`,
				String.raw`\begin{aligned} \sym{cost}{C_j}(p) &= \sym{c2}{c_{2,j}}\,p^2 + \sym{c1}{c_{1,j}}\,p \\ \sym{c1}{c_{1,j}} &\sim \mathcal U(\text{fuel range}), \quad \sym{c2}{c_{2,j}} = c_{2,f}\,(0.8 + 0.4\,\sym{u}{u_j}) \end{aligned}`
			]
		},
		{
			heading: 'Synchronous areas',
			text: 'In the United States, China, Australia and Indonesia, buses fall into geographic AC areas, joined by a tree of HVDC links between the closest top-level buses of each pair. A joint economic dispatch sets each area’s export {Fh}, and one scale {alpha} keeps every link within 5% of the smaller area’s demand {Pz} per link {degz}.',
			equations: [
				String.raw`\begin{aligned} \sym{Th}{T_h} &= \sym{alpha}{\alpha}\,\sym{Fh}{F_h} \\ \sym{alpha}{\alpha} &= \min\Bigl(1,\ \min_h \frac{0.05\,\min_{z \in h} \sym{Pz}{P_z}/\sym{degz}{\deg_z}}{|\sym{Fh}{F_h}|}\Bigr) \end{aligned}`,
				String.raw`\bar T_h = \max\bigl(|\sym{Th}{T_h}| / 0.8,\ 1\bigr)`
			]
		},
		{
			heading: 'Planning case',
			text: 'The corridor plan is a greedy heuristic after Garver’s flow-driven expansion and solves no optimization: it loads each island with the least-cost dispatch {pg} at peak, found by bisection on the price {lambda}, with the HVDC transfers as fixed loads. A lossless DC power flow, solved with PowerIO’s grounded Laplacian factor or conjugate gradients as the fallback, puts that dispatch on the corridors.',
			equations: [
				String.raw`\sym{pg}{p^g_j} = \operatorname{clamp}\Bigl(\frac{\sym{lambda}{\lambda} - \sym{c1}{c_{1,j}}}{2\,\sym{c2}{c_{2,j}}},\ 0,\ \sym{pmax}{\bar p_j}\Bigr), \qquad \sum_{j \in I} \sym{pg}{p^g_j} = \sum_{i \in I} \sym{pd}{p^d_i}`,
				String.raw`\sym{Lap}{\mathbf L}\,\sym{theta}{\theta} = \sym{pg}{p^g} - \sym{pd}{p^d}, \qquad \sym{f}{f_k} = \sym{bk}{b_k}\,\sym{nk}{n_k}\,(\sym{theta}{\theta_i} - \sym{theta}{\theta_j})`
			]
		},
		{
			heading: 'Circuits and voltage',
			text: 'A corridor gets the circuits {nk} that hold its planned flow within 90% of their rating, after a step-down bank grows in 50 MVA steps up to the line’s rating; in the transmission design, a corridor that would need more than two raises its ends a level instead. Added circuits draw flow, so the plan repeats for up to 64 rounds, and a corridor at the cap with no higher level left is reported.',
			equations: [
				String.raw`\sym{nk}{n_k} = \Bigl\lceil \frac{|\sym{f}{f_k}|}{0.9\,\sym{sbar}{\bar s_k}} \Bigr\rceil \le \begin{cases} 6 & \text{below 100 kV, layered} \\ 4 & \text{otherwise} \end{cases}`,
				String.raw`\sym{nk}{n_k} > 2 \;\Rightarrow\; \text{raise both ends a level}`
			]
		},
		{
			heading: 'Angle spread',
			text: 'In the transmission design, during the first 48 rounds, an island whose planning angles span more than asin 0.7 (44.4°) is stiffened on the corridors with the largest first-order gain {gk}, up to 5% of its corridors per round. Each takes a full-size bank, or a raise to the top level while fewer than 35% of buses sit there, or another circuit while there are fewer than 1.6 branches per bus.',
			equations: [
				String.raw`\max_I \sym{theta}{\theta} - \min_I \sym{theta}{\theta} > \arcsin 0.7`,
				String.raw`\sym{psi}{\psi} = \sym{Lap}{\mathbf L}^{-1}(e_{\mathrm{lead}} - e_{\mathrm{lag}}), \qquad \sym{gk}{g_k} = \sym{bk}{b_k}\,(\sym{theta}{\theta_i} - \sym{theta}{\theta_j})(\sym{psi}{\psi_i} - \sym{psi}{\psi_j})`
			]
		},
		{
			heading: 'Branch count',
			text: 'Circuits the branch factor {beta} still leaves go to the corridors with the heaviest planned loading. A plan that needs more circuits than the target raises the warning branch_target_exceeded.',
			equations: [
				String.raw`\textstyle\sum_k \sym{nk}{n_k} \ge \operatorname{round}(\sym{beta}{\beta}\,\sym{N}{N})`
			]
		},
		{
			heading: 'Reactive support',
			text: 'While a loaded bus lies more than 100 km of corridor from every generator and condenser, the farthest such bus gets a synchronous condenser {qc}. Then, at a flat 1.02 pu with angles from a fast decoupled solve of the planning dispatch, a bus whose need {need} exceeds half its machines’ reactive range gets a capacitor or reactor {Bi}.',
			equations: [
				String.raw`\sym{qc}{q^c} = \pm\max\bigl(0.5\,p^d_{\mathrm{served}},\ 5\bigr)`,
				String.raw`\sym{need}{q^{\mathrm n}_i} = \sym{qd}{q^d_i} + \textstyle\sum_{k \ni i} q_{k,i}(1.02,\ \sym{theta}{\theta})`,
				String.raw`\begin{aligned} \sym{Bi}{B_i} &= \bigl(\sym{need}{q^{\mathrm n}_i} - \operatorname{clamp}(\sym{need}{q^{\mathrm n}_i},\ \tfrac12 \underline q_i,\ \tfrac12 \bar q_i)\bigr) / 1.02^2 \\ &\text{installed when } |\sym{Bi}{B_i}| \ge 5 \end{aligned}`
			]
		},
		{
			heading: 'Validation',
			text: 'The DC OPF runs on each electrical island with its own reference, each HVDC link replaced by a load {Th} at its sending bus and a fixed generator at its receiving bus, and nothing is shed. The AC power flow then starts from the stored 1.02 pu profile and planning angles, with generators at the DC dispatch when it is feasible, and counts the buses outside 0.95 to 1.05 pu.',
			equations: [
				String.raw`\sym{tau}{\tau_k} = |\sym{f}{f_k}| / \sym{sbar}{\bar s_k}, \qquad \sym{eta}{\eta} = \frac{\#\{k : \sym{tau}{\tau_k} \ge 0.999\}}{\#\{k\}}`,
				String.raw`\sym{taumax}{\tau_{\max}} = \max_k \sym{tau}{\tau_k}, \qquad \sym{tau90}{\tau_{90}} = \sym{tau}{\tau}_{(\operatorname{round}(0.9(K - 1)))}`
			]
		},
		{
			heading: 'Capacitors removed at validation',
			text: 'When the AC power flow of a synthetic grid converges with a bus above {Vem}, the capacitor banks at every bus above {Vpl} are removed and the flow is solved again, at most 4 times, with the warning capacitors_removed_at_validation. If a converged flow still leaves a bus outside the emergency limits, the warning ac_pf_voltage_out_of_band names the worst bus.',
			equations: [
				String.raw`\begin{aligned} &\text{while converged and } \max_i \sym{Vm}{|V_i|} > \sym{Vem}{\bar V^{\mathrm{em}}}\text{:} \\ &\quad \sym{Bi}{B_i} \leftarrow 0 \ \text{ where } \sym{Bi}{B_i} > 0 \text{ and } \sym{Vm}{|V_i|} > \sym{Vpl}{\bar V^{\mathrm{pl}}} \\ &\quad \text{stop if none was removed, else solve again} \\ &\text{at most 4 rounds} \end{aligned}`
			]
		},
		{
			heading: 'Calibration objective',
			text: 'Calibration scores each DC OPF with {J}, a weighted sum of squared misses against reference ranges: infeasibility, worst loading {taumax} above 0.95, 90th-percentile loading {tau90} below 0.25, binding fraction {eta} above 0.08 and capacity {Gt} short of the reserve margin. Mean degree {degbar} and top-level share {hV} also enter, but no parameter moves them.',
			equations: [
				String.raw`\begin{aligned} \sym{J}{J} = {} & 10 \cdot [\text{infeasible}] + 4\,(\sym{taumax}{\tau_{\max}} - 0.95)_+^2 \\ & + (0.25 - \sym{tau90}{\tau_{90}})_+^2 + 2\,(\sym{eta}{\eta} - 0.08)_+^2 \\ & + 2\,\bigl(1 + \sym{rm}{\gamma} - \sym{Gt}{G}/\sym{Lt}{L}\bigr)_+^2 \\ & + 0.5\,\operatorname{dist}\bigl(\sym{degbar}{\overline{\deg}},\ [2.2, 3]\bigr)^2 \\ & + 0.5\,\operatorname{dist}\bigl(\sym{hV}{h_V},\ [0.08, 0.35]\bigr)^2 \end{aligned}`
			]
		},
		{
			heading: 'Calibration steps',
			text: 'Each step applies the first move that fits, reruns the DC OPF and keeps the move only if {J} falls; calibration stops at the first rejected move, after 6 steps, or when no move is left. Scales stay within 0.8 to 1.5, notches {notch} have no bound, load is never scaled, and a changed branch gets the rating basis calibrated.',
			equations: [
				String.raw`\sym{sbar}{\bar s_k} = \bar s^{\,0}_k\,\sym{kc}{k_c}\,1.15^{\sym{notch}{m_k}}, \qquad \sym{pmax}{\bar p_j} = \bar p^{\,0}_j\,\sym{kf}{k_f}`,
				String.raw`\begin{aligned} \text{infeasible} &\Rightarrow \sym{kc}{k_c} \leftarrow 1.1\,\sym{kc}{k_c} \text{ for all } c \\ \sym{taumax}{\tau_{\max}} > 0.95 &\Rightarrow \sym{notch}{m_k} \mathrel{+}= 1 \text{ where } \sym{tau}{\tau_k} > 0.95 \\ \sym{Gt}{G} < (1 + \sym{rm}{\gamma})\sym{Lt}{L} &\Rightarrow \sym{kf}{k_f} \leftarrow \sym{kf}{k_f}\,(1 + \sym{rm}{\gamma})\sym{Lt}{L}/\sym{Gt}{G} \\ \sym{tau90}{\tau_{90}} < 0.25 &\Rightarrow \sym{kc}{k_c} \leftarrow 0.9\,\sym{kc}{k_c} \text{ for the least loaded } c \end{aligned}`,
				String.raw`J_{\mathrm{new}} < \sym{J}{J} - 10^{-9}`
			]
		},
		{
			heading: 'Converged',
			text: 'The report calls calibration converged when the five operational terms of {J} are zero. That status says nothing about mean degree, top-level share or the AC power flow.',
			equations: [
				String.raw`\begin{aligned} &\text{DC OPF feasible}, \quad \sym{taumax}{\tau_{\max}} \le 0.95, \quad \sym{tau90}{\tau_{90}} \ge 0.25, \\ &\sym{eta}{\eta} \le 0.08, \quad \sym{Gt}{G} \ge (1 + \sym{rm}{\gamma})\,\sym{Lt}{L} \end{aligned}`
			]
		},
		{
			heading: 'Layered regions',
			text: 'A region whose ladder reaches below 100 kV and whose dominant subdivision has its own ladder is sited in layers instead: meshed top-level sites, subtransmission pockets fed from step-downs, and tap junctions. Its bus count follows load, a quarter of its buses host generators, and its plan keeps every bus at its level and has no angle target.',
			equations: [
				String.raw`\sym{N}{N} = \max\Bigl(\Bigl\lceil \frac{\sym{P}{P}}{10 \cdot 78 / \sym{b}{b}} \Bigr\rceil,\ 14\Bigr)`
			]
		},
		{
			heading: 'OpenStreetMap mode',
			text: 'With mapped data, substations, lines and plants come from OpenStreetMap, and the plan only measures the peak dispatch on the mapped circuits {nosm}. If a DC OPF of the mapped network is infeasible and reinforcement is on (the default), the plan adds parallel circuits marked synthetic, and reactive banks are sized after calibration from the constrained DC dispatch.',
			equations: [
				String.raw`\textstyle\sum_k \sym{nk}{n_k} \text{ target} = \sum_k \sym{nosm}{n^{\mathrm{OSM}}_k}`,
				String.raw`\text{circuit } i \text{ of corridor } k \text{ is synthetic} \iff i > \sym{nosm}{n^{\mathrm{OSM}}_k}`
			]
		},
		{
			heading: 'Same request, same grid',
			text: 'Each stage draws from its own ChaCha8 stream, seeded from the request seed and the stage’s tag, so a request and places table give the same module on the same build and platform. The module’s name carries the first 16 hex digits of the request hash {H}.',
			equations: [
				String.raw`\begin{aligned} \mathrm{stream}_t &= \operatorname{ChaCha8}\bigl(\operatorname{mix}(z_t)\bigr) \\ z_t &= \mathrm{seed} \oplus t \cdot \mathtt{0x9e3779b97f4a7c15} \end{aligned}`,
				String.raw`\sym{H}{H} = \operatorname{SHA\text{-}256}\bigl(\operatorname{canonical}(\mathrm{request})\bigr)`
			]
		}
	],
	symbols: [
		{
			id: 'E',
			tex: String.raw`E_c`,
			meaning: 'Yearly electricity demand of country c',
			unit: 'TWh'
		},
		{
			id: 'kappa',
			tex: String.raw`\kappa`,
			meaning: 'Peak factor, 1.3 unless the request states one'
		},
		{ id: 'Pnat', tex: String.raw`\bar P_c`, meaning: 'Peak demand of country c', unit: 'MW' },
		{
			id: 'e',
			tex: String.raw`e`,
			meaning: 'Share of country c’s population living in its listed places, at most 1'
		},
		{
			id: 'h',
			tex: String.raw`h`,
			meaning: 'Share of country c’s listed population inside the region, at most 1'
		},
		{ id: 'a', tex: String.raw`a`, meaning: 'Share of country c’s area the region covers' },
		{
			id: 'Pc',
			tex: String.raw`P_c`,
			meaning: 'Peak demand the region takes from country c',
			unit: 'MW'
		},
		{ id: 'n', tex: String.raw`n_p`, meaning: 'Population of place p' },
		{ id: 'dp', tex: String.raw`d_p`, meaning: 'Peak demand of place p', unit: 'MW' },
		{
			id: 'Ps',
			tex: String.raw`P_s`,
			meaning:
				'Peak demand of US state s: its yearly sales as an average load times its measured peak factor, 1.55 where none is measured, or the request’s',
			unit: 'MW'
		},
		{
			id: 'dbar',
			tex: String.raw`\bar d`,
			meaning: 'Demand per person the request states',
			unit: 'kW'
		},
		{ id: 'A', tex: String.raw`A`, meaning: 'Spherical area of the region', unit: 'km²' },
		{
			id: 'b',
			tex: String.raw`b`,
			meaning: 'Density base: 28, 52 or 78 buses for low, medium or high density'
		},
		{ id: 'NA', tex: String.raw`N_A`, meaning: 'Bus count from the area alone' },
		{
			id: 'P',
			tex: String.raw`P`,
			meaning: 'Peak demand of the region, the sum over its places',
			unit: 'MW'
		},
		{ id: 'N', tex: String.raw`N`, meaning: 'Number of sited buses' },
		{ id: 'Na', tex: String.raw`N_a`, meaning: 'Buses placed on the most populous places' },
		{
			id: 'D',
			tex: String.raw`D`,
			meaning:
				'Population surface: each place’s people spread over a Gaussian kernel of 24 km, cut at 72 km'
		},
		{
			id: 'rho',
			tex: String.raw`\rho`,
			meaning:
				'Probability of keeping a candidate point; after 400 tries per bus, the rest are uniform'
		},
		{
			id: 'sep',
			tex: String.raw`\delta`,
			meaning: 'Least distance between sited buses',
			unit: 'km'
		},
		{
			id: 'rank',
			tex: String.raw`\mathrm{rank}_i`,
			meaning: 'Place of bus i in siting order, from 0 to 1'
		},
		{ id: 't', tex: String.raw`t_i`, meaning: 'Voltage tier of bus i; 0 is the top level' },
		{
			id: 'R',
			tex: String.raw`R`,
			meaning: 'Radius within which a place shares its demand',
			unit: 'km'
		},
		{
			id: 'w',
			tex: String.raw`w_b`,
			meaning:
				'Place demand gathered at bus b; at low fidelity, or with no places, 0.45 + u^1.8 instead'
		},
		{ id: 'u', tex: String.raw`u`, meaning: 'Seeded uniform draw in [0, 1)' },
		{ id: 'pd', tex: String.raw`p^d_b`, meaning: 'Active load at bus b', unit: 'MW' },
		{ id: 'qd', tex: String.raw`q^d_b`, meaning: 'Reactive load at bus b', unit: 'MVAr' },
		{ id: 'phi', tex: String.raw`\varphi`, meaning: 'Load angle of the request’s power factor' },
		{
			id: 'cap',
			tex: String.raw`\bar p^d(V)`,
			meaning:
				'Load cap of a bus at voltage V: 150, 300, 1000, 2500 or 7000 MW for the 69, 115 and 138, 230, 345 and 500 kV classes, times V over the class voltage; none above',
			unit: 'MW'
		},
		{ id: 'Ec', tex: String.raw`|E_I|`, meaning: 'Number of corridors on island I' },
		{
			id: 'beta',
			tex: String.raw`\beta`,
			meaning: 'Branch factor: 1.18, 1.32 or 1.45 by density unless the request states one'
		},
		{ id: 'nI', tex: String.raw`n_I`, meaning: 'Buses on island I' },
		{
			id: 'MI',
			tex: String.raw`M_I`,
			meaning: 'Most loops added between top-level buses on island I'
		},
		{ id: 'len', tex: String.raw`\ell_k`, meaning: 'Length of corridor k', unit: 'km' },
		{ id: 'nk', tex: String.raw`n_k`, meaning: 'Circuits on corridor k' },
		{
			id: 'V',
			tex: String.raw`V`,
			meaning: 'Base voltage of a bus, or of a line’s higher bus',
			unit: 'kV'
		},
		{
			id: 'rp',
			tex: String.raw`r'`,
			meaning: 'Resistance per km of the conductor class',
			unit: 'Ω/km'
		},
		{
			id: 'xp',
			tex: String.raw`x'`,
			meaning: 'Reactance per km of the conductor class',
			unit: 'Ω/km'
		},
		{
			id: 'bp',
			tex: String.raw`b'`,
			meaning: 'Charging susceptance per km of the conductor class',
			unit: 'µS/km'
		},
		{
			id: 'spr',
			tex: String.raw`s_k`,
			meaning:
				'Seeded impedance factor of corridor k, raised to the power 0.6 from the 345 kV class up'
		},
		{
			id: 'sig',
			tex: String.raw`\sigma`,
			meaning: 'Width of the impedance factor: 0.08 at high fidelity, 0.16 at low'
		},
		{ id: 'Zb', tex: String.raw`Z_b`, meaning: 'Impedance base on 100 MVA', unit: 'Ω' },
		{ id: 'r', tex: String.raw`r_k`, meaning: 'Series resistance of one circuit', unit: 'pu' },
		{ id: 'x', tex: String.raw`x_k`, meaning: 'Series reactance of one circuit', unit: 'pu' },
		{
			id: 'bsh',
			tex: String.raw`b^{\mathrm{sh}}_k`,
			meaning: 'Charging susceptance of one circuit',
			unit: 'pu'
		},
		{
			id: 'sbar',
			tex: String.raw`\bar s_k`,
			meaning: 'Rating of one circuit (rate A)',
			unit: 'MVA'
		},
		{
			id: 'Sth',
			tex: String.raw`S_{\mathrm{th}}`,
			meaning: 'Thermal rating of the conductor class',
			unit: 'MVA'
		},
		{
			id: 'SIL',
			tex: String.raw`\mathrm{SIL}`,
			meaning: 'Surge impedance loading of the conductor class',
			unit: 'MW'
		},
		{ id: 'nu', tex: String.raw`\nu`, meaning: 'Line voltage over the class voltage' },
		{
			id: 'm',
			tex: String.raw`m(\ell)`,
			meaning: 'St. Clair loadability in multiples of SIL (Dunlop, Gutman and Marchenko, 1979)'
		},
		{ id: 'ST', tex: String.raw`S_T`, meaning: 'Size of a step-down transformer', unit: 'MVA' },
		{ id: 'kT', tex: String.raw`k_i`, meaning: 'Transformer corridors at the lower bus i' },
		{ id: 'pgi', tex: String.raw`\bar p^g_i`, meaning: 'Generator nameplate at bus i', unit: 'MW' },
		{
			id: 'zT',
			tex: String.raw`z_T`,
			meaning:
				'Impedance on the transformer’s own base: 0.12 up to 100 MVA, 0.125 up to 400 MVA, 0.13 above',
			unit: 'pu'
		},
		{
			id: 'XR',
			tex: String.raw`(X/R)_T`,
			meaning: 'Reactance over resistance: 25, 35 or 45 by the same sizes'
		},
		{ id: 'Ng', tex: String.raw`N_g`, meaning: 'Number of generator buses' },
		{ id: 'deg', tex: String.raw`\deg_i`, meaning: 'Corridors at bus i' },
		{ id: 'pi', tex: String.raw`\pi_f`, meaning: 'Share of fuel f in the capacity mix' },
		{
			id: 'muf',
			tex: String.raw`\mu_f,\ \sigma_f`,
			meaning: 'Log-mean and log-spread of fuel f’s unit size'
		},
		{ id: 'wf', tex: String.raw`w_f`, meaning: 'Weight of fuel f in each unit’s draw' },
		{ id: 'GI', tex: String.raw`G_I`, meaning: 'Nameplate of island I', unit: 'MW' },
		{ id: 'LI', tex: String.raw`L_I`, meaning: 'Load of island I', unit: 'MW' },
		{
			id: 'rm',
			tex: String.raw`\gamma`,
			meaning: 'Reserve margin, 0.18 unless the request states one'
		},
		{ id: 'cbar', tex: String.raw`\bar c`, meaning: 'Firm credit of the capacity mix' },
		{
			id: 'cf',
			tex: String.raw`c_f`,
			meaning:
				'Firm credit of fuel f: 0.95 for gas, coal and nuclear, 0.8 hydro, 0.2 wind, 0.35 solar, 0.9 storage and other'
		},
		{ id: 'Ga', tex: String.raw`G_a`, meaning: 'Capacity target of adequacy area a', unit: 'MW' },
		{
			id: 'omega',
			tex: String.raw`\omega_a`,
			meaning: 'Weight of adequacy area a: its load L_a, at least 0.05 of the mean area load',
			unit: 'MW'
		},
		{
			id: 'gcap',
			tex: String.raw`\bar p^g(V)`,
			meaning:
				'Generation cap of a bus at voltage V: 60, 400, 1200, 2700, 4000 or 6000 MW for the 69, 115 and 138, 230, 345, 500 and 765 kV classes, times V over the class voltage',
			unit: 'MW'
		},
		{ id: 'pmax', tex: String.raw`\bar p_j`, meaning: 'Nameplate of unit j', unit: 'MW' },
		{
			id: 'qlim',
			tex: String.raw`\bar q_j,\ \underline q_j`,
			meaning: 'Reactive limits of unit j',
			unit: 'MVAr'
		},
		{ id: 'cost', tex: String.raw`C_j`, meaning: 'Cost of unit j at output p', unit: '$/h' },
		{ id: 'c1', tex: String.raw`c_{1,j}`, meaning: 'Linear cost of unit j', unit: '$/MWh' },
		{ id: 'c2', tex: String.raw`c_{2,j}`, meaning: 'Quadratic cost of unit j', unit: '$/MW²h' },
		{
			id: 'Fh',
			tex: String.raw`F_h`,
			meaning: 'Transfer on link h that the area exports require',
			unit: 'MW'
		},
		{
			id: 'alpha',
			tex: String.raw`\alpha`,
			meaning: 'Scale of the whole link schedule, at most 1'
		},
		{ id: 'Th', tex: String.raw`T_h`, meaning: 'Scheduled transfer on HVDC link h', unit: 'MW' },
		{ id: 'Pz', tex: String.raw`P_z`, meaning: 'Peak demand of synchronous area z', unit: 'MW' },
		{ id: 'degz', tex: String.raw`\deg_z`, meaning: 'HVDC links of synchronous area z' },
		{
			id: 'pg',
			tex: String.raw`p^g_j`,
			meaning: 'Planning dispatch of unit j, and its sum at a bus',
			unit: 'MW'
		},
		{
			id: 'lambda',
			tex: String.raw`\lambda`,
			meaning: 'Price that balances an island’s dispatch with its load',
			unit: '$/MWh'
		},
		{
			id: 'Lap',
			tex: String.raw`\mathbf L`,
			meaning:
				'Susceptance-weighted Laplacian of an island, grounded at its reference generator’s bus'
		},
		{
			id: 'theta',
			tex: String.raw`\theta_i`,
			meaning: 'Planning voltage angle at bus i',
			unit: 'rad'
		},
		{
			id: 'f',
			tex: String.raw`f_k`,
			meaning: 'Flow on corridor k, or on branch k in the DC OPF',
			unit: 'MW'
		},
		{
			id: 'bk',
			tex: String.raw`b_k`,
			meaning: 'Series susceptance of one circuit of corridor k',
			unit: 'pu'
		},
		{
			id: 'psi',
			tex: String.raw`\psi`,
			meaning: 'Angles under a unit transfer from the lagging to the leading bus'
		},
		{
			id: 'gk',
			tex: String.raw`g_k`,
			meaning: 'First-order narrowing of the spread per added circuit on corridor k'
		},
		{
			id: 'qc',
			tex: String.raw`q^c`,
			meaning: 'Reactive range of a condenser, from half the load it serves',
			unit: 'MVAr'
		},
		{
			id: 'need',
			tex: String.raw`q^{\mathrm n}_i`,
			meaning: 'Reactive power bus i needs at 1.02 pu: its load and what its branches draw',
			unit: 'MVAr'
		},
		{
			id: 'Bi',
			tex: String.raw`B_i`,
			meaning: 'Shunt bank at bus i rated at 1 pu, to 0.1 MVAr; positive is a capacitor',
			unit: 'MVAr'
		},
		{
			id: 'Vm',
			tex: String.raw`|V_i|`,
			meaning: 'Voltage magnitude at bus i in the AC power flow',
			unit: 'pu'
		},
		{
			id: 'Vem',
			tex: String.raw`\bar V^{\mathrm{em}}`,
			meaning: 'Upper emergency voltage limit, 1.1 unless the request sets another',
			unit: 'pu'
		},
		{
			id: 'Vpl',
			tex: String.raw`\bar V^{\mathrm{pl}}`,
			meaning: 'Upper normal voltage limit, 1.05 unless the request sets another',
			unit: 'pu'
		},
		{ id: 'tau', tex: String.raw`\tau_k`, meaning: 'Loading of branch k in the DC OPF' },
		{ id: 'taumax', tex: String.raw`\tau_{\max}`, meaning: 'Largest branch loading' },
		{
			id: 'tau90',
			tex: String.raw`\tau_{90}`,
			meaning:
				'90th-percentile branch loading: entry round(0.9(K − 1)), from 0, of the K solved loadings in ascending order'
		},
		{
			id: 'eta',
			tex: String.raw`\eta`,
			meaning: 'Binding fraction: share of branches at a loading of 0.999 or more'
		},
		{
			id: 'J',
			tex: String.raw`J`,
			meaning:
				'Calibration objective. The degree and top-level ranges follow Birchfield et al., IEEE TPWRS 32(4) 2017, Table II, the loading targets its Section IV, and the binding-fraction bound the ACTIVSg base cases'
		},
		{ id: 'Gt', tex: String.raw`G`, meaning: 'Nameplate in service', unit: 'MW' },
		{ id: 'Lt', tex: String.raw`L`, meaning: 'Load in service', unit: 'MW' },
		{ id: 'degbar', tex: String.raw`\overline{\deg}`, meaning: 'Mean nodal degree' },
		{ id: 'hV', tex: String.raw`h_V`, meaning: 'Share of buses at the top level' },
		{ id: 'kc', tex: String.raw`k_c`, meaning: 'Rating scale of line class c' },
		{ id: 'kf', tex: String.raw`k_f`, meaning: 'Capacity scale of fuel f' },
		{ id: 'notch', tex: String.raw`m_k`, meaning: 'Rating notches on branch k' },
		{
			id: 'nosm',
			tex: String.raw`n^{\mathrm{OSM}}_k`,
			meaning: 'Circuits OpenStreetMap maps on corridor k'
		},
		{
			id: 'H',
			tex: String.raw`H`,
			meaning:
				'Request hash: SHA-256 of the request as JSON with sorted keys and no whitespace, without fallback_from'
		}
	],
	sensitivities: []
};

export default note;
