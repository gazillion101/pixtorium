"""Fast style transfer (Johnson, Alahi, Fei-Fei 2016), written from the paper and
the BSD-3 pytorch/examples recipe: TransformerNet + VGG16 perceptual loss.
"""
import argparse, glob, os, random, time, json
import torch, torch.nn as nn, torch.nn.functional as F
import torchvision
from torchvision import transforms
from PIL import Image

class ConvLayer(nn.Module):
    def __init__(s, i, o, k, st):
        super().__init__(); s.pad = nn.ReflectionPad2d(k // 2); s.conv = nn.Conv2d(i, o, k, st)
    def forward(s, x): return s.conv(s.pad(x))
class Res(nn.Module):
    def __init__(s, c):
        super().__init__(); s.c1 = ConvLayer(c, c, 3, 1); s.n1 = nn.InstanceNorm2d(c, affine=True)
        s.c2 = ConvLayer(c, c, 3, 1); s.n2 = nn.InstanceNorm2d(c, affine=True)
    def forward(s, x):
        y = F.relu(s.n1(s.c1(x))); y = s.n2(s.c2(y)); return x + y
class Up(nn.Module):
    def __init__(s, i, o, k):
        super().__init__(); s.c = ConvLayer(i, o, k, 1)
    def forward(s, x): return s.c(F.interpolate(x, scale_factor=2, mode="nearest"))
class TransformerNet(nn.Module):
    def __init__(s, w=32):
        super().__init__()
        s.c1 = ConvLayer(3, w, 9, 1); s.n1 = nn.InstanceNorm2d(w, affine=True)
        s.c2 = ConvLayer(w, 2*w, 3, 2); s.n2 = nn.InstanceNorm2d(2*w, affine=True)
        s.c3 = ConvLayer(2*w, 4*w, 3, 2); s.n3 = nn.InstanceNorm2d(4*w, affine=True)
        s.res = nn.Sequential(*[Res(4*w) for _ in range(5)])
        s.u1 = Up(4*w, 2*w, 3); s.n4 = nn.InstanceNorm2d(2*w, affine=True)
        s.u2 = Up(2*w, w, 3); s.n5 = nn.InstanceNorm2d(w, affine=True)
        s.c4 = ConvLayer(w, 3, 9, 1)
    def forward(s, x):  # x: 0..1 RGB
        x = x * 255.0
        y = F.relu(s.n1(s.c1(x))); y = F.relu(s.n2(s.c2(y))); y = F.relu(s.n3(s.c3(y)))
        y = s.res(y); y = F.relu(s.n4(s.u1(y))); y = F.relu(s.n5(s.u2(y)))
        return s.c4(y) / 255.0   # 0..1 (unclamped)

class VGG(nn.Module):
    def __init__(s):
        super().__init__()
        f = torchvision.models.vgg16(weights=torchvision.models.VGG16_Weights.IMAGENET1K_V1).features.eval()
        s.sl = nn.ModuleList([f[:4], f[4:9], f[9:16], f[16:23]])
        for p in s.parameters(): p.requires_grad = False
        s.register_buffer("m", torch.tensor([0.485, 0.456, 0.406]).view(1, 3, 1, 1))
        s.register_buffer("s", torch.tensor([0.229, 0.224, 0.225]).view(1, 3, 1, 1))
    def forward(s, x):
        x = (x - s.m) / s.s; out = []
        for l in s.sl: x = l(x); out.append(x)
        return out  # relu1_2, relu2_2, relu3_3, relu4_3
def gram(f):
    b, c, h, w = f.shape; f = f.view(b, c, h * w); return f.bmm(f.transpose(1, 2)) / (c * h * w)

class DS(torch.utils.data.Dataset):
    def __init__(s, files, size): s.f = files; s.t = transforms.Compose([transforms.RandomResizedCrop(size, scale=(0.35, 1.0), ratio=(0.75, 1.33)), transforms.RandomHorizontalFlip(), transforms.ToTensor()])
    def __len__(s): return len(s.f)
    def __getitem__(s, i): return s.t(Image.open(s.f[i]).convert("RGB"))

def main():
    a = argparse.ArgumentParser()
    a.add_argument("--style"); a.add_argument("--content", default="content"); a.add_argument("--out")
    a.add_argument("--iters", type=int, default=6000); a.add_argument("--bs", type=int, default=8); a.add_argument("--size", type=int, default=256)
    a.add_argument("--style-size", type=int, default=512); a.add_argument("--cw", type=float, default=1.0); a.add_argument("--sw", type=float, default=1e5)
    a.add_argument("--tv", type=float, default=1e-5); a.add_argument("--lr", type=float, default=2e-3)
    a = a.parse_args()
    torch.manual_seed(559); random.seed(559)
    dev = "cuda"
    files = sorted(glob.glob(a.content + "/*.jpg")); dl = torch.utils.data.DataLoader(DS(files, a.size), batch_size=a.bs, shuffle=True, num_workers=6, drop_last=True)
    net = TransformerNet().to(dev); vgg = VGG().to(dev)
    si = Image.open(a.style).convert("RGB"); w, h = si.size; sc = a.style_size / max(w, h)
    si = si.resize((round(w * sc), round(h * sc)), Image.LANCZOS)
    st = transforms.ToTensor()(si).unsqueeze(0).to(dev)
    with torch.no_grad(): sg = [gram(f) for f in vgg(st)]
    opt = torch.optim.Adam(net.parameters(), lr=a.lr); sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, a.iters, eta_min=a.lr * 0.05)
    it = 0; t0 = time.time()
    while it < a.iters:
        for x in dl:
            x = x.to(dev); y = net(x)
            fx = vgg(x); fy = vgg(y)
            lc = F.mse_loss(fy[1], fx[1])
            ls = sum(F.mse_loss(gram(f), g.expand(x.shape[0], -1, -1)) for f, g in zip(fy, sg))
            tv = (y[:, :, 1:, :] - y[:, :, :-1, :]).abs().mean() + (y[:, :, :, 1:] - y[:, :, :, :-1]).abs().mean()
            loss = a.cw * lc + a.sw * ls + a.tv * tv * 1e3
            opt.zero_grad(); loss.backward(); opt.step(); sched.step(); it += 1
            if it % 200 == 0: print(f"{it} c={lc.item():.4f} s={ls.item()*a.sw:.4f} tv={tv.item():.4f} {time.time()-t0:.0f}s mem={torch.cuda.max_memory_allocated()/2**30:.1f}G", flush=True)
            if it >= a.iters: break
    torch.save(net.state_dict(), a.out)
if __name__ == "__main__": main()
