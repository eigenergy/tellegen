# Study an electrical network

<a id="tellegen"></a>

[Open Tellegen](https://tellegen.dev/) to solve a power network, trace the
power flowing through a line and compare changes to demand or equipment.
Calculations run in your browser. You can start without installing software
or creating an account.

<a id="start-here"></a>

## Start with a network

**Have a case file?** Select **Choose files** or drop the network and its
coordinates or diagram together. Check the [file formats](local-case-files.md#supported-files),
[choose a calculation](calculations.md) and
[read the results](read-network.md). The app keeps local files on your
device. Geographic views request [map tiles](privacy.md#current-demo) by
default.

**Need a case?** Choose **Generate** and open the 60-bus Michigan grid.
[Compare two demand sites](first-study.md) to see why two locations with
the same generation cost can put very different loads on a line. Or open
[Examples](https://tellegen.dev/?examples) to explore a larger system.

## Continue a study

[Save and reopen a study](studies.md) to keep inputs and results together.
[Screen contingencies](contingency.md) to check how an outage affects the
remaining network. For a feeder with several conductors, start with
[distribution power flow](multiconductor-pf.md).

<a id="run-the-demo-locally"></a>
<a id="requirements"></a>
<a id="build-and-run"></a>
<a id="repository-folders"></a>
<a id="check-changes"></a>
<a id="getting-started"></a>
<a id="getting-started-run-the-demo-locally"></a>
<a id="getting-started-requirements"></a>
<a id="getting-started-build-and-run"></a>
<a id="getting-started-repository-folders"></a>
<a id="getting-started-check-changes"></a>

## Build with Tellegen

Run a calculation from [JavaScript](browser-example.md),
[Python](python.md) or [Rust](native.md). To embed the map and controls,
[start with the Svelte viewer](framework-quickstart.md). To work on
Tellegen itself, see [local setup](https://github.com/eigenergy/tellegen/blob/main/docs/README.md#run-the-application-locally)
and the [contributor guide](https://github.com/eigenergy/tellegen/blob/main/CONTRIBUTING.md).

## Check a result

Use the [model equations](formulations.md) to match solver assumptions
and units. Review the [sensitivity limits](sensitivity-interface.md),
[validation methods](validation.md) and [benchmark results](benchmark-results.md)
before comparing calculations.
