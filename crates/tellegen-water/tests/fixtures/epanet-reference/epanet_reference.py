"""Run EPANET 2.2 (the toolkit bundled with WNTR) step by step over an .inp
file and write every hydraulic instant EPANET takes (ENrunH/ENnextH):
heads at every node, flows and statuses at every link, in the input
file's own units (feet and GPM for Net1-3)."""
import csv, sys
import wntr
from wntr.epanet.toolkit import ENepanet

EN_HEAD, EN_FLOW, EN_STATUS = 10, 8, 11

def run(inp, out_prefix, scratch):
    wn = wntr.network.WaterNetworkModel(inp)
    nodes, links = list(wn.node_name_list), list(wn.link_name_list)
    en = ENepanet(version=2.2)
    en.ENopen(inp, scratch + "/run.rpt", scratch + "/run.bin")
    ni = [en.ENgetnodeindex(n) for n in nodes]
    li = [en.ENgetlinkindex(l) for l in links]
    en.ENopenH()
    en.ENinitH(0)
    rows_h, rows_q, rows_s = [], [], []
    while True:
        t = en.ENrunH()
        rows_h.append([t] + ["%.9g" % en.ENgetnodevalue(i, EN_HEAD) for i in ni])
        rows_q.append([t] + ["%.9g" % en.ENgetlinkvalue(i, EN_FLOW) for i in li])
        rows_s.append([t] + ["%d" % en.ENgetlinkvalue(i, EN_STATUS) for i in li])
        if en.ENnextH() <= 0:
            break
    en.ENcloseH()
    en.ENclose()
    for suffix, header, rows in (("heads", nodes, rows_h), ("flows", links, rows_q), ("status", links, rows_s)):
        with open(f"{out_prefix}.{suffix}.csv", "w", newline="") as f:
            w = csv.writer(f, lineterminator="\n")
            w.writerow(["time_s"] + header)
            w.writerows(rows)
    print(out_prefix.split("/")[-1], len(rows_h), "instants:", [r[0] for r in rows_h])

if __name__ == "__main__":
    run(sys.argv[1], sys.argv[2], sys.argv[3])
