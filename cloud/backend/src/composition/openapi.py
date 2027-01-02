"""Keep published OpenAPI component names independent of internal package moves."""

from fastapi import FastAPI


class PublicAPI(FastAPI):
    def openapi(self):
        schema = super().openapi()
        # FastAPI qualifies both CheckoutRequest models by their module paths.
        # Keep the wire ID used by existing billing SDKs without faking a Python module.
        models = schema.get("components", {}).get("schemas", {})
        internal = "src__platform__commerce__billing__models__CheckoutRequest"
        public = "src__platform__billing__models__CheckoutRequest"
        if internal in models:
            if public in models:
                raise ValueError("Conflicting billing checkout schemas")
            models[public] = models.pop(internal)
            _rename_reference(
                schema, f"#/components/schemas/{internal}", f"#/components/schemas/{public}"
            )
        return schema


def _rename_reference(value, source: str, target: str) -> None:
    if isinstance(value, list):
        for item in value:
            _rename_reference(item, source, target)
    elif isinstance(value, dict):
        if value.get("$ref") == source:
            value["$ref"] = target
        for item in value.values():
            _rename_reference(item, source, target)
