"""
ModelDock Local Diffusers Inference Bridge.
Exposes minimal OpenAI-compatible endpoints:
  GET  /health
  GET  /v1/models
  POST /v1/images/generations
  POST /v1/images/edits
"""

import argparse
import base64
import io
import os
import time
from typing import Optional

from fastapi import FastAPI, HTTPException
from pydantic import BaseModel
import uvicorn

app = FastAPI(title="ModelDock Diffusers Bridge", version="0.1.0")

STATE = {
    "model_path": "",
    "model_id": "",
    "pipeline_cls": "auto",
    "device": "cpu",
    "pipe": None,
    "loaded": False,
    "load_error": None,
}


class ImageGenRequest(BaseModel):
    prompt: str
    model: Optional[str] = None
    size: Optional[str] = "1024x1024"
    num_inference_steps: Optional[int] = 12
    seed: Optional[int] = None


class ImageEditRequest(BaseModel):
    prompt: str
    image_b64: str
    model: Optional[str] = None
    num_inference_steps: Optional[int] = 12
    seed: Optional[int] = None


def _parse_size(size_str: str):
    try:
        w, h = size_str.lower().split("x", 1)
        return max(256, min(2048, int(w))), max(256, min(2048, int(h)))
    except Exception:
        return 1024, 1024


def _ensure_loaded():
    if STATE["loaded"]:
        return
    try:
        import torch
        from diffusers import AutoPipelineForText2Image

        dtype = torch.bfloat16 if torch.cuda.is_available() else torch.float32
        device = "cuda" if torch.cuda.is_available() else "cpu"
        STATE["device"] = device

        target = STATE["model_path"] or STATE["model_id"]
        if STATE["pipeline_cls"] == "ideogram46":
            from diffusers import Ideogram46Pipeline
            pipe = Ideogram46Pipeline.from_pretrained(target, torch_dtype=dtype)
        else:
            pipe = AutoPipelineForText2Image.from_pretrained(target, torch_dtype=dtype)

        if device == "cuda":
            vram_gb = torch.cuda.get_device_properties(0).total_memory / (1024 ** 3)
            if vram_gb < 22:
                pipe.enable_model_cpu_offload()
            else:
                pipe.to("cuda")
        STATE["pipe"] = pipe
        STATE["loaded"] = True
    except Exception as exc:
        STATE["load_error"] = str(exc)
        raise HTTPException(status_code=500, detail=f"Failed loading model: {exc}")


@app.get("/health")
def health():
    return {
        "ok": True,
        "loaded": STATE["loaded"],
        "model": STATE["model_id"],
        "device": STATE["device"],
        "error": STATE["load_error"],
    }


@app.get("/v1/models")
def list_models():
    return {
        "object": "list",
        "data": [
            {
                "id": STATE["model_id"] or os.path.basename(STATE["model_path"]),
                "object": "model",
                "owned_by": "modeldock",
            }
        ],
    }


@app.post("/v1/images/generations")
def generate_image(req: ImageGenRequest):
    _ensure_loaded()
    import torch

    w, h = _parse_size(req.size or "1024x1024")
    gen = None
    if req.seed is not None:
        gen = torch.Generator(STATE["device"]).manual_seed(req.seed)

    result = STATE["pipe"](
        prompt=req.prompt,
        width=w,
        height=h,
        num_inference_steps=req.num_inference_steps or 12,
        generator=gen,
    ).images[0]

    buf = io.BytesIO()
    result.save(buf, format="PNG")
    b64 = base64.b64encode(buf.getvalue()).decode("ascii")
    return {"created": int(time.time()), "data": [{"b64_json": b64}]}


@app.post("/v1/images/edits")
def edit_image(req: ImageEditRequest):
    _ensure_loaded()
    import torch
    from PIL import Image

    raw = base64.b64decode(req.image_b64)
    ref_img = Image.open(io.BytesIO(raw)).convert("RGB")
    gen = None
    if req.seed is not None:
        gen = torch.Generator(STATE["device"]).manual_seed(req.seed)

    if STATE["pipeline_cls"] == "ideogram46":
        result = STATE["pipe"](
            prompt=req.prompt,
            reference_images=[[ref_img]],
            num_inference_steps=req.num_inference_steps or 12,
            generator=gen,
        ).images[0]
    else:
        result = STATE["pipe"](
            prompt=req.prompt,
            image=ref_img,
            num_inference_steps=req.num_inference_steps or 12,
            generator=gen,
        ).images[0]

    buf = io.BytesIO()
    result.save(buf, format="PNG")
    b64 = base64.b64encode(buf.getvalue()).decode("ascii")
    return {"created": int(time.time()), "data": [{"b64_json": b64}]}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--model-id", default="")
    parser.add_argument("--pipeline", default="auto", choices=["auto", "ideogram46"])
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=7865)
    args = parser.parse_args()

    STATE["model_path"] = args.model
    STATE["model_id"] = args.model_id or args.model
    STATE["pipeline_cls"] = args.pipeline
    uvicorn.run(app, host=args.host, port=args.port, log_level="info")


if __name__ == "__main__":
    main()
