"""Evaluate molecular energies and analytic forces on CPU or GPU4PySCF."""

from time import perf_counter
import numpy as np

from molecular_qm import geometry, metadata, parser, reference, run_cli, solve


def backend_options(cli):
    cli.add_argument("--device", choices=["cpu", "cuda"], default="cpu")
    cli.add_argument("--density-fit", action="store_true")
    return cli


class Engine:
    """One fresh SCF per geometry. Inputs in angstrom, outputs in atomic units."""

    def __init__(self, args):
        self.args = args
        self.info = dict(device=args.device, density_fit=args.density_fit)
        self.cp = None
        self.calls = 0
        if args.device == "cuda":
            import cupy as cp
            if not cp.cuda.runtime.getDeviceCount():
                raise RuntimeError("no CUDA device visible")
            import gpu4pyscf
            self.cp = cp
            dev = cp.cuda.Device()
            name = cp.cuda.runtime.getDeviceProperties(dev.id)["name"]
            self.info.update(cupy=cp.__version__, gpu4pyscf=gpu4pyscf.__version__,
                             gpu=str(name), device_id=dev.id)

    def evaluate(self, symbols, xyz):
        mf = reference(self.args, symbols, xyz)
        if self.args.density_fit:
            mf = mf.density_fit()
        if self.cp is not None:
            mf = mf.to_gpu()
        solve(mf)
        if self.cp is not None and not isinstance(mf.mo_coeff[0], self.cp.ndarray):
            raise RuntimeError("expected CUDA molecular orbitals")
        grad = mf.nuc_grad_method()
        if self.args.method != "hf":
            grad.grid_response = True
        forces = -grad.kernel()
        if self.cp is not None:
            forces = self.cp.asnumpy(forces)
            self.cp.cuda.get_current_stream().synchronize()
        if forces.shape != xyz.shape or not np.isfinite(forces).all():
            raise RuntimeError("invalid nuclear forces")
        self.calls += 1
        return mf, forces

    def point(self, symbols, xyz):
        mf, forces = self.evaluate(symbols, xyz)
        return float(mf.e_tot), forces


def compare(energy, forces, cpu_energy, cpu_forces):
    de = abs(energy - cpu_energy)
    df = float(np.max(np.abs(forces - cpu_forces)))
    if not (de <= 1e-6 and df <= 1e-5):
        raise RuntimeError(f"CPU parity failed: |dE|={de} Eh, max |dF|={df} Eh/bohr")
    return dict(abs_energy_error_eh=de, max_component_error_eh_per_bohr=df)


def calculate(args):
    if args.check_cpu and args.device != "cuda":
        raise ValueError("--check-cpu requires --device cuda")
    ids, symbols, xyz = geometry(args)
    engine = Engine(args)
    start = perf_counter()
    mf, forces = engine.evaluate(symbols, xyz)
    elapsed = perf_counter() - start
    report = metadata(args, ids, mf)
    report.update(backend=engine.info, wall_seconds=elapsed, forces_eh_per_bohr=forces.tolist())
    if args.check_cpu:
        from argparse import Namespace
        cpu = Engine(Namespace(**{**vars(args), "device": "cpu"}))
        start = perf_counter()
        energy, values = cpu.point(symbols, xyz)
        report["cpu_wall_seconds"] = perf_counter() - start
        report["parity"] = compare(float(mf.e_tot), forces, energy, values)
    return report


def command():
    cli = backend_options(parser(__doc__, modes=False))
    cli.add_argument("--check-cpu", action="store_true", help="require matching CPU energy and forces")
    return cli


if __name__ == "__main__":
    run_cli(command(), calculate)
