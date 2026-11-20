#!/usr/bin/env bash
# The graphics card pack for a `gpu-cuda` build (OM-32): ONNX Runtime 1.26's
# CUDA module and NVIDIA's CUDA 12 libraries, from the official packages
# (Microsoft's on NuGet, NVIDIA's on PyPI), each checked against the SHA-256
# recorded here, the needed files taken out into one folder.
#
#   scripts/gpu_pack.sh [DIR]     # default: the models folder's gpu-cuda12/
#
# Downloads about 1.9 GB (kept in DIR/.downloads until it is complete);
# the folder holds about 3 GB after.
set -euo pipefail
DIR=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/pixtorium/models/gpu-cuda12}
mkdir -p "$DIR/.downloads"
say() { echo "[$(date +%H:%M:%S)] $*"; }

# URL, SHA-256, and the files to take from it.
PACKAGES=(
"https://www.nuget.org/api/v2/package/Microsoft.ML.OnnxRuntime.Gpu.Linux/1.26.0 cf7943f58b9360fe1448c4baf40ac12ce4175978ecd3fe6f21a4c00976f63a59 libonnxruntime.so libonnxruntime_providers_shared.so libonnxruntime_providers_cuda.so"
"https://files.pythonhosted.org/packages/bc/46/a92db19b8309581092a3add7e6fceb4c301a3fd233969856a8cbf042cd3c/nvidia_cuda_runtime_cu12-12.9.79-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl 25bba2dfb01d48a9b59ca474a1ac43c6ebf7011f1b0b8cc44f54eb6ac48a96c3 libcudart.so.12"
"https://files.pythonhosted.org/packages/7b/ea/9b6c36aef90766eebb4763aded157039e797ae9789c9c216e960d1d3cd47/nvidia_cublas_cu12-12.9.3.13-py3-none-manylinux_2_27_x86_64.whl d7d51055f161b317c7105ddaae90e71eda059026074ffef93cf7cde2886bfe72 libcublas.so.12 libcublasLt.so.12"
"https://files.pythonhosted.org/packages/b8/85/e4af82cc9202023862090bfca4ea827d533329e925c758f0cde964cb54b7/nvidia_cuda_nvrtc_cu12-12.9.86-py3-none-manylinux2010_x86_64.manylinux_2_12_x86_64.whl 210cf05005a447e29214e9ce50851e83fc5f4358df8b453155d5e1918094dcb4 libnvrtc.so.12 libnvrtc-builtins.so.12.9"
"https://files.pythonhosted.org/packages/31/44/193a0e171750ca9f8320626e8a1f2381e4077a65e69e2fb9708bd479e34a/nvidia_curand_cu12-10.3.10.19-py3-none-manylinux_2_27_x86_64.whl 49b274db4780d421bd2ccd362e1415c13887c53c214f0d4b761752b8f9f6aa1e libcurand.so.10"
"https://files.pythonhosted.org/packages/95/f4/61e6996dd20481ee834f57a8e9dca28b1869366a135e0d42e2aa8493bdd4/nvidia_cufft_cu12-11.4.1.4-py3-none-manylinux2014_x86_64.manylinux_2_17_x86_64.whl c67884f2a7d276b4b80eb56a79322a95df592ae5e765cf1243693365ccab4e28 libcufft.so.11"
"https://files.pythonhosted.org/packages/2a/16/be895437624ae0400bda2b4bb69336cdb43346545e54edb15389d193a3b3/nvidia_cudnn_cu12-9.28.1.4-py3-none-manylinux_2_27_x86_64.whl cbcf6f33c77fef3aa61d3fec36f2e89b07eb27d65b9f369c1adf3cfee08c2c21 libcudnn.so.9 libcudnn_graph.so.9 libcudnn_ops.so.9 libcudnn_heuristic.so.9 libcudnn_adv.so.9 libcudnn_cnn.so.9 libcudnn_engines_precompiled.so.9 libcudnn_engines_runtime_compiled.so.9 libcudnn_engines_tensor_ir.so.9 libcudnn_ext.so.9"
)

for entry in "${PACKAGES[@]}"; do
  read -r url sum files <<<"$entry"
  have=1
  for f in $files; do [ -f "$DIR/$f" ] || have=0; done
  [ $have = 1 ] && continue
  dl="$DIR/.downloads/$(basename "${url%%\?*}")"
  if [ ! -f "$dl" ] || [ "$(sha256sum "$dl" | cut -d' ' -f1)" != "$sum" ]; then
    say "downloading $(basename "$dl")"
    curl -fsSL --retry 3 -o "$dl.part" "$url"
    mv "$dl.part" "$dl"
  fi
  [ "$(sha256sum "$dl" | cut -d' ' -f1)" = "$sum" ] || { echo "checksum mismatch: $dl" >&2; exit 1; }
  for f in $files; do
    member=$(unzip -Z1 "$dl" | grep -m1 -E "(^|/)$(printf '%s' "$f" | sed 's/[.]/\\./g')\$" || true)
    [ -n "$member" ] || { echo "$f is not in $(basename "$dl")" >&2; exit 1; }
    unzip -o -j -q "$dl" "$member" -d "$DIR"
  done
done
# The name ONNX Runtime's library is asked for by.
ln -sf libonnxruntime.so "$DIR/libonnxruntime.so.1"
rm -rf "$DIR/.downloads"
say "ready: $DIR ($(du -sh "$DIR" | cut -f1))"
