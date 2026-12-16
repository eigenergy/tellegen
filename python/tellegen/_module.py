"""Pass a PowerIO module to the native solver through its public wire format."""

from typing import TYPE_CHECKING, Union

if TYPE_CHECKING:
    import powerio

ModuleInput = Union[str, "powerio.PioModule"]


def module_text(module: ModuleInput) -> str:
    if isinstance(module, str):
        return module
    import powerio

    if not isinstance(module, powerio.PioModule):
        raise TypeError("expected a PowerIO module or its serialized text")
    text = powerio.serialize(module).text
    if text is None:
        raise ValueError("PowerIO did not return module text")
    return text
