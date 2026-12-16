"""Pass a PowerIO module to the native solver through its public wire format."""

from typing import TYPE_CHECKING, Any, Union

if TYPE_CHECKING:
    from powerio import PioModule
else:
    PioModule = Any

ModuleInput = Union[str, PioModule]


def module_text(module: ModuleInput) -> str:
    if isinstance(module, str):
        return module
    try:
        import powerio
    except ModuleNotFoundError as exc:
        if exc.name != "powerio":
            raise
        raise TypeError("expected serialized PowerIO module text") from None
    if not isinstance(module, powerio.PioModule):
        raise TypeError("expected a PowerIO module or its serialized text")
    text = powerio.serialize(module).text
    if text is None:
        raise ValueError("PowerIO did not return module text")
    return text
