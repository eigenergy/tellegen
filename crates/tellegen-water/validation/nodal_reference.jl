# Independent reference for the content model: a nodal Newton solve.
#
# It shares nothing with the Rust code path but the input file. It has its
# own EPANET reader (pipes, junctions, reservoirs; SI flow units), and it
# solves the nodal formulation: junction heads are the unknowns, each pipe's
# flow follows from its head difference, q = sign(Δh) (|Δh| / r)^(1/α), and
# Newton's method drives every junction's mass balance to zero. Julia
# standard library only.
#
#   julia nodal_reference.jl network.inp > heads.txt
#
# Output: one `node head` line per junction, heads in metres.

using LinearAlgebra

const FLOW_TO_M3S = Dict("LPS" => 1e-3, "LPM" => 1e-3 / 60, "MLD" => 1000 / 86400,
                         "CMH" => 1 / 3600, "CMD" => 1 / 86400, "CMS" => 1.0)

function read_inp(path)
    junctions = Tuple{String,Float64,Float64}[]   # id, elevation, demand
    reservoirs = Dict{String,Float64}()
    pipes = Tuple{String,String,String,Float64,Float64,Float64}[]  # id, n1, n2, L, D, C
    units = "GPM"
    section = ""
    for raw in eachline(path)
        line = strip(first(split(raw, ';')))
        isempty(line) && continue
        if startswith(line, "[")
            section = uppercase(strip(line, ['[', ']']))
            continue
        end
        t = split(line)
        if section == "JUNCTIONS"
            push!(junctions, (t[1], parse(Float64, t[2]), length(t) >= 3 ? parse(Float64, t[3]) : 0.0))
        elseif section == "RESERVOIRS"
            reservoirs[t[1]] = parse(Float64, t[2])
        elseif section == "PIPES"
            length(t) >= 8 && uppercase(t[8]) != "OPEN" && error("only open pipes are supported")
            length(t) >= 7 && parse(Float64, t[7]) != 0 && error("minor losses are not supported")
            push!(pipes, (t[1], t[2], t[3], parse(Float64, t[4]), parse(Float64, t[5]), parse(Float64, t[6])))
        elseif section == "OPTIONS" && uppercase(t[1]) == "UNITS"
            units = uppercase(t[2])
        elseif section == "OPTIONS" && uppercase(t[1]) == "HEADLOSS"
            uppercase(t[2]) == "H-W" || error("only Hazen-Williams is supported")
        end
    end
    haskey(FLOW_TO_M3S, units) || error("only SI flow units are supported")
    return junctions, reservoirs, pipes, FLOW_TO_M3S[units]
end

function solve(path)
    junctions, reservoirs, pipes, qf = read_inp(path)
    index = Dict(j[1] => i for (i, j) in enumerate(junctions))
    n = length(junctions)
    demand = [j[3] * qf for j in junctions]
    # Hazen-Williams as EPANET states it, 4.727 in feet and cfs, in SI:
    # Δh = k L / (C^1.852 D^4.871) q^1.852, D in m, k = 10.66683.
    k = 4.727 * 0.3048^4.871 / 0.028316846592^1.852
    α = 1.852
    r = [k * p[4] / (p[6]^α * (p[5] / 1000)^4.871) for p in pipes]
    head(h, id) = haskey(index, id) ? h[index[id]] : reservoirs[id]
    # Start every junction at the highest reservoir head less a metre per pipe.
    h = fill(maximum(values(reservoirs)) - 1.0, n)
    for iter in 1:100
        F = -copy(demand)          # inflow − outflow − demand
        J = zeros(n, n)
        for (k, p) in enumerate(pipes)
            dh = head(h, p[2]) - head(h, p[3])
            q = sign(dh) * (abs(dh) / r[k])^(1 / α)
            # dq/d(Δh), with a floor where Δh = 0.
            g = (1 / α) * (max(abs(dh), 1e-12) / r[k])^(1 / α) / max(abs(dh), 1e-12)
            for (node, s) in ((p[2], -1.0), (p[3], 1.0))
                haskey(index, node) || continue
                i = index[node]
                F[i] += s * q
                for (other, t) in ((p[2], 1.0), (p[3], -1.0))
                    haskey(index, other) || continue
                    J[i, index[other]] += s * t * g
                end
            end
        end
        norm(F, Inf) < 1e-15 && return junctions, h, iter
        step = J \ -F
        # Damp large steps; the nodal map is stiff near zero flow.
        λ = min(1.0, 5.0 / max(norm(step, Inf), eps()))
        h .+= λ .* step
    end
    error("nodal Newton did not converge")
end

junctions, h, iters = solve(ARGS[1])
println("# nodal Newton reference, $iters iterations")
for (j, hj) in zip(junctions, h)
    println(j[1], " ", repr(hj))
end
