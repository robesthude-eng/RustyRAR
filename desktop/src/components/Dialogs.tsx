import { t, getLanguage, setLanguage, type Language } from "../lib/i18n";
import React, { useEffect, useState } from "react";
import { AlertCircle, FolderPlus, Lock, Plus, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Alert,
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
  Input,
  Separator,
  Switch,
} from "@/components/ui/primitives";
import { pickFilesOrFolders, pickFolderDestination, pickSaveArchivePath } from "@/lib/tauri";
import { basename, dirname } from "@/lib/format";
import type {
  ArchiveFormat,
  RarOptions,
  CompressionLevel,
  ContextMenuStatus,
  DensityMode,
  ExtractTarget,
  ThemeMode,
  UpdateInfo,
} from "@/types/archive";

/* --- Create Archive Dialog --- */

interface CreateArchiveDialogProps {
  open: boolean;
  initialInputs: string[];
  onOpenChange: (open: boolean) => void;
  onConfirm: (opts: {
    inputs: string[];
    outputPath: string;
    format: ArchiveFormat;
    level: CompressionLevel;
    password: string | null;
    threads: number;
    rar?: RarOptions;
  }) => void;
}

const FORMAT_EXT: Record<ArchiveFormat, string> = {
  zip: "zip",
  seven_z: "7z",
  tar_gz: "tar.gz",
  zst: "zst",
  tar: "tar",
  tar_zst: "tar.zst",
  gz: "gz",
  rar: "rar",
};

export function CreateArchiveDialog({
  open,
  initialInputs,
  onOpenChange,
  onConfirm,
}: CreateArchiveDialogProps) {
  const [inputs, setInputs] = useState<string[]>(initialInputs);
  const [format, setFormat] = useState<ArchiveFormat>("zip");
  const [level, setLevel] = useState<CompressionLevel>("normal");
  const [outputPath, setOutputPath] = useState<string>("");
  const [encrypt, setEncrypt] = useState(false);
  const [password, setPassword] = useState("");
  const [threads, setThreads] = useState<string>("0");
  const [rarLevel, setRarLevel] = useState<number>(3);
  const [rarSolid, setRarSolid] = useState(false);
  const [rarEncryptHeaders, setRarEncryptHeaders] = useState(false);
  const [rarRecovery, setRarRecovery] = useState<number>(0);
  const [rarVolumeMb, setRarVolumeMb] = useState<string>("");
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setInputs(initialInputs);
    setErr(null);
    setEncrypt(false);
    setPassword("");
    if (initialInputs.length > 0) {
      const first = initialInputs[0];
      const base = basename(first).replace(/\.[^.]+$/, "") || "archive";
      const sep = first.includes("\\") ? "\\" : "/";
      setOutputPath(`${dirname(first)}${sep}${base}.${FORMAT_EXT[format]}`);
    } else {
      setOutputPath("");
    }
  }, [open, initialInputs]);

  const handleFormatChange = (next: ArchiveFormat) => {
    setFormat(next);
    if (next !== "zip" && next !== "seven_z" && next !== "rar") {
      setEncrypt(false);
      setPassword("");
    }
    if (outputPath) {
      const stripped = outputPath.replace(/\.(zip|7z|tar\.gz|tar\.zst|tgz|tzst|tar|gz|zst)$/i, "");
      setOutputPath(`${stripped}.${FORMAT_EXT[next]}`);
    }
  };

  const supportsAes = format === "zip" || format === "seven_z";
  const supportsPassword = supportsAes || format === "rar";
  const volumeMbNum = Number.parseInt(rarVolumeMb, 10);
  const volumeOk = rarVolumeMb.trim() === "" || (Number.isFinite(volumeMbNum) && volumeMbNum > 0);

  const addItems = async (dir: boolean) => {
    const picked = await pickFilesOrFolders(dir);
    if (picked.length === 0) return;
    setInputs((prev) => Array.from(new Set([...prev, ...picked])));
    if (!outputPath && picked[0]) {
      const first = picked[0];
      const base = basename(first).replace(/\.[^.]+$/, "") || "archive";
      const sep = first.includes("\\") ? "\\" : "/";
      setOutputPath(`${dirname(first)}${sep}${base}.${FORMAT_EXT[format]}`);
    }
  };

  const browseOutput = async () => {
    const def = outputPath || `archive.${FORMAT_EXT[format]}`;
    const chosen = await pickSaveArchivePath(def, FORMAT_EXT[format]);
    if (chosen) setOutputPath(chosen);
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (inputs.length === 0) {
      setErr(t("Add at least one file or folder to compress."));
      return;
    }
    if (!outputPath.trim()) {
      setErr(t("Choose an output archive path."));
      return;
    }
    if (encrypt && !password.trim()) {
      setErr("Enter an AES-256 encryption password or turn encryption off.");
      return;
    }
    if (format === "rar" && rarEncryptHeaders && !(encrypt && password.trim())) {
      setErr("Encrypting file names needs a password.");
      return;
    }
    if (!volumeOk) {
      setErr("Volume size must be a whole number of MB.");
      return;
    }
    onConfirm({
      inputs,
      outputPath: outputPath.trim(),
      format,
      level,
      password: encrypt && supportsPassword ? password : null,
      threads: Math.max(0, Number.parseInt(threads, 10) || 0),
      rar:
        format === "rar"
          ? {
              level: rarLevel,
              solid: rarSolid,
              encryptHeaders: rarEncryptHeaders,
              recoveryPercent: rarRecovery,
              volumeSize: volumeOk && Number.isFinite(volumeMbNum) ? volumeMbNum * 1024 * 1024 : null,
            }
          : undefined,
    });
    onOpenChange(false);
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent wide>
        <form onSubmit={submit}>
          <DialogHeader>
            <DialogTitle>{t("Create archive")}</DialogTitle>
            <DialogDescription>
              Compress files and folders with multi-threaded workers and optional AES-256 encryption.
            </DialogDescription>
          </DialogHeader>

          <FieldGroup className="mt-4">
            <Field>
              <div className="flex items-center justify-between">
                <FieldLabel>Source files & folders ({inputs.length})</FieldLabel>
                <div className="flex items-center gap-1.5">
                  <Button type="button" size="xs" variant="outline" onClick={() => addItems(false)}>
                    <Plus data-icon="inline-start" />
                    Add files
                  </Button>
                  <Button type="button" size="xs" variant="outline" onClick={() => addItems(true)}>
                    <FolderPlus data-icon="inline-start" />
                    Add folders
                  </Button>
                </div>
              </div>
              <div className="max-h-28 overflow-y-auto rounded-[var(--rr-r-8)] border border-[var(--rr-line)] bg-[var(--rr-wash)] p-1.5">
                {inputs.length === 0 ? (
                  <p className="px-2 py-2 text-[12px] text-[var(--rr-text-subtle)]">
                    No inputs selected yet.
                  </p>
                ) : (
                  inputs.map((item) => (
                    <div
                      key={item}
                      className="flex items-center justify-between gap-2 rounded-[var(--rr-r-4)] px-2 py-1 text-[12px] hover:bg-[var(--rr-wash)]"
                    >
                      <span className="truncate font-mono text-foreground">{item}</span>
                      <button
                        type="button"
                        onClick={() => setInputs((p) => p.filter((x) => x !== item))}
                        aria-label={`Remove ${basename(item)}`}
                        className="shrink-0 cursor-pointer text-[var(--rr-text-subtle)] hover:text-[var(--rr-danger)]"
                      >
                        <Trash2 className="size-3.5" />
                      </button>
                    </div>
                  ))
                )}
              </div>
            </Field>

            <div className="grid grid-cols-2 gap-3">
              <Field>
                <FieldLabel htmlFor="create-format">{t("Archive format")}</FieldLabel>
                <Select value={format} onValueChange={(v) => handleFormatChange(v as ArchiveFormat)}>
                  <SelectTrigger id="create-format" aria-label={t("Archive format")}>
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="zip">ZIP (.zip)</SelectItem>
                      <SelectItem value="seven_z">7-Zip (.7z)</SelectItem>
                      <SelectItem value="rar">RAR (.rar)</SelectItem>
                      <SelectItem value="tar_gz">TAR + GZip (.tar.gz)</SelectItem>
                      <SelectItem value="zst">Zstandard (.zst)</SelectItem>
                      <SelectItem value="tar_zst">TAR + Zstd (.tar.zst)</SelectItem>
                      <SelectItem value="tar">TAR (.tar)</SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>
              </Field>

              <Field>
                <FieldLabel htmlFor="create-level">{t("Compression level")}</FieldLabel>
                <Select value={level} onValueChange={(v) => setLevel(v as CompressionLevel)}>
                  <SelectTrigger id="create-level" aria-label={t("Compression level")}>
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="store">Store (fastest, 0%)</SelectItem>
                      <SelectItem value="fast">{t("Fast")}</SelectItem>
                      <SelectItem value="normal">{t("Normal")}</SelectItem>
                      <SelectItem value="maximum">{t("Maximum")}</SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>
              </Field>
            </div>

            <Field>
              <FieldLabel htmlFor="create-output">{t("Destination archive")}</FieldLabel>
              <div className="flex gap-2">
                <Input
                  id="create-output"
                  value={outputPath}
                  onChange={(e) => setOutputPath(e.target.value)}
                  placeholder="C:\Users\...\archive.zip"
                />
                <Button type="button" variant="outline" onClick={browseOutput}>
                  Browse…
                </Button>
              </div>
            </Field>

            <div className="grid grid-cols-[1fr_140px] gap-3">
              <Field orientation="horizontal" className="rounded-[var(--rr-r-8)] border border-[var(--rr-line)] px-3 py-2">
                <div className="flex flex-col">
                  <FieldLabel className="flex items-center gap-1.5">
                    <Lock className="size-3.5 text-[var(--rr-text-muted)]" />
                    AES-256 encryption
                  </FieldLabel>
                  <FieldDescription>
                    {supportsPassword ? t("Encrypt archive entries") : "Available for ZIP, 7Z and RAR"}
                  </FieldDescription>
                </div>
                <Switch
                  checked={encrypt}
                  disabled={!supportsPassword}
                  onCheckedChange={setEncrypt}
                  aria-label="Enable AES-256 encryption"
                />
              </Field>

              <Field>
                <FieldLabel htmlFor="threads-input">{t("Worker threads")}</FieldLabel>
                <Input
                  id="threads-input"
                  type="number"
                  min={0}
                  max={64}
                  value={threads}
                  onChange={(e) => setThreads(e.target.value)}
                  placeholder="0 = Auto"
                />
              </Field>
            </div>

            {format === "rar" ? (
              <div className="grid gap-3 rounded-[var(--rr-r-8)] border border-[var(--rr-line)] p-3">
                <div className="grid grid-cols-3 gap-3">
                  <Field>
                    <FieldLabel htmlFor="rar-level">{t("RAR level (0-5)")}</FieldLabel>
                    <Input
                      id="rar-level"
                      type="number"
                      min={0}
                      max={5}
                      value={rarLevel}
                      onChange={(e) => setRarLevel(Math.min(5, Math.max(0, Number.parseInt(e.target.value, 10) || 0)))}
                    />
                  </Field>
                  <Field>
                    <FieldLabel htmlFor="rar-recovery">{t("Recovery record %")}</FieldLabel>
                    <Input
                      id="rar-recovery"
                      type="number"
                      min={0}
                      max={100}
                      value={rarRecovery}
                      onChange={(e) => setRarRecovery(Math.min(100, Math.max(0, Number.parseInt(e.target.value, 10) || 0)))}
                    />
                  </Field>
                  <Field>
                    <FieldLabel htmlFor="rar-volume">{t("Volume size MB")}</FieldLabel>
                    <Input
                      id="rar-volume"
                      type="number"
                      min={1}
                      value={rarVolumeMb}
                      onChange={(e) => setRarVolumeMb(e.target.value)}
                      placeholder={t("Empty = one file")}
                    />
                  </Field>
                </div>
                <div className="flex flex-wrap gap-4">
                  <label className="flex items-center gap-2 text-sm">
                    <Switch checked={rarSolid} onCheckedChange={setRarSolid} aria-label={t("Solid archive")} />
                    {t("Solid archive")}
                  </label>
                  <label className="flex items-center gap-2 text-sm">
                    <Switch
                      checked={rarEncryptHeaders}
                      onCheckedChange={setRarEncryptHeaders}
                      aria-label={t("Encrypt file names too")}
                    />
                    {t("Encrypt file names too")}
                  </label>
                </div>
              </div>
            ) : null}

            {encrypt && supportsPassword ? (
              <Field>
                <FieldLabel htmlFor="create-password">{t("Encryption password")}</FieldLabel>
                <Input
                  id="create-password"
                  type="password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder={t("Enter strong password")}
                  autoFocus
                />
              </Field>
            ) : null}

            {err ? (
              <Alert variant="destructive">
                <AlertCircle className="size-4 shrink-0" />
                <span>{err}</span>
              </Alert>
            ) : null}
          </FieldGroup>

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit">{t("Create archive")}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/* --- Extract Custom / Options Dialog --- */

interface ExtractDialogProps {
  open: boolean;
  archivePath: string;
  selectedCount: number;
  onOpenChange: (open: boolean) => void;
  onConfirm: (target: ExtractTarget, overwrite: boolean, password: string | null) => void;
}

export function ExtractDialog({
  open,
  archivePath,
  selectedCount,
  onOpenChange,
  onConfirm,
}: ExtractDialogProps) {
  const [mode, setMode] = useState<"to_folder" | "here" | "custom">("custom");
  const [customDir, setCustomDir] = useState<string>(dirname(archivePath));
  const [overwrite, setOverwrite] = useState(true);
  const [password, setPassword] = useState("");

  useEffect(() => {
    if (open) {
      setCustomDir(dirname(archivePath));
      setPassword("");
    }
  }, [open, archivePath]);

  const browse = async () => {
    const dir = await pickFolderDestination(t("Extract files to"));
    if (dir) setCustomDir(dir);
  };

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    const target: ExtractTarget =
      mode === "here"
        ? { mode: "here" }
        : mode === "to_folder"
          ? { mode: "to_folder" }
          : { mode: "custom", path: customDir };
    onConfirm(target, overwrite, password || null);
    onOpenChange(false);
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <form onSubmit={submit}>
          <DialogHeader>
            <DialogTitle>{t("Extract archive")}</DialogTitle>
            <DialogDescription>
              {selectedCount > 0
                ? `Extracting ${selectedCount} selected item(s) with Zip-Slip path sanitization.`
                : `Extracting all files from ${basename(archivePath)}.`}
            </DialogDescription>
          </DialogHeader>

          <FieldGroup className="mt-4">
            <Field>
              <FieldLabel htmlFor="extract-mode">{t("Extraction mode")}</FieldLabel>
              <Select value={mode} onValueChange={(v) => setMode(v as typeof mode)}>
                <SelectTrigger id="extract-mode" aria-label={t("Extraction mode")}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    <SelectItem value="custom">{t("Extract to custom path")}</SelectItem>
                    <SelectItem value="to_folder">{t("Extract to archive folder")}</SelectItem>
                    <SelectItem value="here">Extract here (beside archive)</SelectItem>
                  </SelectGroup>
                </SelectContent>
              </Select>
            </Field>

            {mode === "custom" ? (
              <Field>
                <FieldLabel htmlFor="extract-dir">{t("Destination folder")}</FieldLabel>
                <div className="flex gap-2">
                  <Input
                    id="extract-dir"
                    value={customDir}
                    onChange={(e) => setCustomDir(e.target.value)}
                  />
                  <Button type="button" variant="outline" onClick={browse}>
                    Browse…
                  </Button>
                </div>
              </Field>
            ) : null}

            <Field>
              <FieldLabel htmlFor="extract-pw">Password (if encrypted)</FieldLabel>
              <Input
                id="extract-pw"
                type="password"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                placeholder={t("Leave blank if unencrypted")}
              />
            </Field>

            <Field orientation="horizontal">
              <FieldLabel>{t("Overwrite existing files")}</FieldLabel>
              <Switch checked={overwrite} onCheckedChange={setOverwrite} />
            </Field>
          </FieldGroup>

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit">{t("Extract files")}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/* --- Password Prompt Dialog --- */

interface PasswordDialogProps {
  open: boolean;
  archiveName: string;
  errorMessage: string | null;
  onOpenChange: (open: boolean) => void;
  onSubmit: (password: string) => void;
}

export function PasswordDialog({
  open,
  archiveName,
  errorMessage,
  onOpenChange,
  onSubmit,
}: PasswordDialogProps) {
  const [pw, setPw] = useState("");

  useEffect(() => {
    if (open) setPw("");
  }, [open]);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            onSubmit(pw);
          }}
        >
          <DialogHeader>
            <DialogTitle>{t("Password required")}</DialogTitle>
            <DialogDescription>
              Enter the password for {archiveName} to decrypt its contents.
            </DialogDescription>
          </DialogHeader>

          <FieldGroup className="mt-4">
            <Field>
              <FieldLabel htmlFor="archive-pw-prompt">{t("Password")}</FieldLabel>
              <Input
                id="archive-pw-prompt"
                type="password"
                value={pw}
                onChange={(e) => setPw(e.target.value)}
                autoFocus
              />
            </Field>

            {errorMessage ? (
              <Alert variant="destructive">
                <AlertCircle className="size-4 shrink-0" />
                <span>{errorMessage}</span>
              </Alert>
            ) : null}
          </FieldGroup>

          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
              Cancel
            </Button>
            <Button type="submit">{t("Unlock archive")}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/* --- Settings & OS Integration Dialog --- */

interface SettingsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  theme: ThemeMode;
  onThemeChange: (theme: ThemeMode) => void;
  density: DensityMode;
  onDensityChange: (density: DensityMode) => void;
  contextMenuStatus: ContextMenuStatus;
  onToggleContextMenu: (enable: boolean) => Promise<void>;
  appVersion: string;
  updateInfo: UpdateInfo | null;
  checkingUpdate: boolean;
  installingUpdate: boolean;
  updateError: string | null;
  onCheckUpdate: () => Promise<void>;
  onInstallUpdate: () => Promise<void>;
}

export function SettingsDialog({
  open,
  onOpenChange,
  theme,
  onThemeChange,
  density,
  onDensityChange,
  contextMenuStatus,
  onToggleContextMenu,
  appVersion,
  updateInfo,
  checkingUpdate,
  installingUpdate,
  updateError,
  onCheckUpdate,
  onInstallUpdate,
}: SettingsDialogProps) {
  const [savingCtx, setSavingCtx] = useState(false);
  const [ctxErr, setCtxErr] = useState<string | null>(null);

  const handleCtxToggle = async (next: boolean) => {
    setSavingCtx(true);
    setCtxErr(null);
    try {
      await onToggleContextMenu(next);
    } catch (e) {
      setCtxErr(String(e));
    } finally {
      setSavingCtx(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent wide>
        <DialogHeader>
          <DialogTitle>{t("Settings")}</DialogTitle>
          <DialogDescription>
            Customize appearance, row density, and Windows Explorer shell integration.
          </DialogDescription>
        </DialogHeader>

        <FieldGroup className="mt-4">
          <div className="grid grid-cols-2 gap-3">
            <Field>
              <FieldLabel htmlFor="settings-theme">{t("Color theme")}</FieldLabel>
              <Select value={theme} onValueChange={(v) => onThemeChange(v as ThemeMode)}>
                <SelectTrigger id="settings-theme" aria-label={t("Color theme")}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    <SelectItem value="light">Light (Fluent)</SelectItem>
                    <SelectItem value="dark">Dark (Near-black)</SelectItem>
                    <SelectItem value="gray">Soft gray (Classic dark)</SelectItem>
                  </SelectGroup>
                </SelectContent>
              </Select>
            </Field>

            <Field>
              <FieldLabel htmlFor="settings-density">{t("List density")}</FieldLabel>
              <Select value={density} onValueChange={(v) => onDensityChange(v as DensityMode)}>
                <SelectTrigger id="settings-density" aria-label={t("List density")}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectGroup>
                    <SelectItem value="compact">Compact (24 px)</SelectItem>
                    <SelectItem value="standard">Standard (32 px)</SelectItem>
                    <SelectItem value="comfortable">Comfortable (40 px)</SelectItem>
                  </SelectGroup>
                </SelectContent>
              </Select>
            </Field>
          </div>

          <Field className="mt-3">
            <FieldLabel htmlFor="settings-language">{t("Language")}</FieldLabel>
            <Select
              value={getLanguage()}
              onValueChange={(v) => {
                setLanguage(v as Language);
                window.location.reload();
              }}
            >
              <SelectTrigger id="settings-language" aria-label={t("Language")}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectGroup>
                  <SelectItem value="en">English</SelectItem>
                  <SelectItem value="ru">Русский</SelectItem>
                </SelectGroup>
              </SelectContent>
            </Select>
          </Field>

          <Separator className="my-1" />

          <Field orientation="horizontal">
            <div className="flex flex-col pr-4">
              <FieldLabel>{t("Windows Explorer context menu")}</FieldLabel>
              <FieldDescription>
                Adds t("Compress with RustyRAR") and t("Extract Here") to right-click menus under current user (HKCU, reversible, no admin required).
              </FieldDescription>
            </div>
            <Switch
              checked={contextMenuStatus.enabled}
              disabled={!contextMenuStatus.supported || savingCtx}
              onCheckedChange={handleCtxToggle}
              aria-label={t("Enable Windows Explorer context menu")}
            />
          </Field>

          {ctxErr ? (
            <Alert variant="destructive">
              <AlertCircle className="size-4 shrink-0" />
              <span>{ctxErr}</span>
            </Alert>
          ) : null}

          <Separator className="my-1" />

          {/* Updates section */}
          <div className="flex flex-col gap-2.5">
            <div className="flex items-center justify-between gap-3">
              <div className="flex flex-col gap-0.5">
                <span className="text-[13px] font-medium text-foreground">{t("Updates")}</span>
                <span className="text-[12px] text-[var(--rr-text-subtle)]">
                  {checkingUpdate
                    ? "Checking GitHub Releases for updates…"
                    : updateInfo?.updateAvailable
                      ? `New version available: v${updateInfo.latestVersion} (installed: v${appVersion})`
                      : updateInfo
                        ? `You are up to date (v${appVersion})`
                        : `Current version: v${appVersion}`}
                </span>
              </div>
              <div className="flex shrink-0 items-center gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  disabled={checkingUpdate || installingUpdate}
                  onClick={() => void onCheckUpdate()}
                >
                  {checkingUpdate ? "Checking…" : t("Check now")}
                </Button>
                {updateInfo?.updateAvailable && updateInfo.installerUrl && updateInfo.installerName ? (
                  <Button
                    size="sm"
                    disabled={installingUpdate}
                    onClick={() => void onInstallUpdate()}
                  >
                    {installingUpdate ? "Updating…" : t("Update now")}
                  </Button>
                ) : null}
              </div>
            </div>

            {updateInfo?.updateAvailable && updateInfo.notes ? (
              <div className="max-h-24 overflow-y-auto rounded-[var(--rr-r-8)] border border-[var(--rr-line)] bg-[var(--rr-surface)] p-2.5 text-[11px] whitespace-pre-wrap text-[var(--rr-text-muted)]">
                {updateInfo.notes.slice(0, 600)}
              </div>
            ) : null}

            {updateError ? (
              <Alert variant="destructive">
                <AlertCircle className="size-4 shrink-0" />
                <span>{updateError}</span>
              </Alert>
            ) : null}
          </div>

          <Separator className="my-1" />

          <div className="flex items-center justify-between gap-4 text-[12px]">
            <div className="flex flex-col gap-0.5">
              <span className="font-medium text-foreground">{t("About RustyRAR")}</span>
              <span className="text-[var(--rr-text-subtle)]">
                Version {appVersion}, fork by robesthude-eng
              </span>
            </div>
            <a
              href="https://github.com/robesthude-eng/rustyrar-rar-create"
              target="_blank"
              rel="noreferrer"
              className="font-medium text-[var(--rr-signal)] hover:underline"
            >
              github.com/robesthude-eng/rustyrar-rar-create
            </a>
          </div>
        </FieldGroup>

        <DialogFooter>
          <Button variant="outline" onClick={() => onOpenChange(false)}>
            Done
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
