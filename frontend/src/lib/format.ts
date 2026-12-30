const MONTHS = [
	'Januari',
	'Februari',
	'Maret',
	'April',
	'Mei',
	'Juni',
	'Juli',
	'Agustus',
	'September',
	'Oktober',
	'November',
	'Desember'
];

/** Rp1.500.000 */
export function rupiah(amount: number | null | undefined): string {
	const n = Math.trunc(Number(amount ?? 0));
	const neg = n < 0;
	const abs = Math.abs(n).toString().replace(/\B(?=(\d{3})+(?!\d))/g, '.');
	return `${neg ? '-' : ''}Rp${abs}`;
}

/** 1.500.000 (without Rp prefix, useful inside inputs or tables) */
export function numberId(val: number | null | undefined): string {
	const n = Math.trunc(Number(val ?? 0));
	return n.toLocaleString('id-ID');
}

/** 30 Desember 2026 */
export function dateId(iso: string | null | undefined): string {
	if (!iso) return '-';
	const part = iso.slice(0, 10);
	const m = part.match(/^(\d{4})-(\d{2})-(\d{2})$/);
	if (!m) return iso;
	const year = Number(m[1]);
	const month = Number(m[2]);
	const day = Number(m[3]);
	return `${day} ${MONTHS[month - 1] ?? ''} ${year}`;
}

/** Desember 2026 */
export function periodId(period: string | null | undefined): string {
	if (!period) return '-';
	const m = period.match(/^(\d{4})-(\d{2})$/);
	if (!m) return period;
	return `${MONTHS[Number(m[2]) - 1] ?? ''} ${m[1]}`;
}

/** Short timestamp in Asia/Jakarta */
export function dateTimeId(iso: string | null | undefined): string {
	if (!iso) return '-';
	const d = new Date(iso);
	if (Number.isNaN(d.getTime())) return iso;
	return new Intl.DateTimeFormat('id-ID', {
		day: 'numeric',
		month: 'short',
		year: 'numeric',
		hour: '2-digit',
		minute: '2-digit',
		timeZone: 'Asia/Jakarta'
	}).format(d);
}

/** Current YYYY-MM in Asia/Jakarta */
export function currentPeriod(): string {
	const parts = new Intl.DateTimeFormat('en-CA', {
		year: 'numeric',
		month: '2-digit',
		timeZone: 'Asia/Jakarta'
	}).formatToParts(new Date());
	const y = parts.find((p) => p.type === 'year')?.value ?? '2026';
	const m = parts.find((p) => p.type === 'month')?.value ?? '12';
	return `${y}-${m}`;
}

/** Today YYYY-MM-DD in Asia/Jakarta */
export function todayIso(): string {
	return new Intl.DateTimeFormat('en-CA', {
		year: 'numeric',
		month: '2-digit',
		day: '2-digit',
		timeZone: 'Asia/Jakarta'
	}).format(new Date());
}

export function statusLabel(state: string): string {
	switch (state) {
		case 'paid':
			return 'Lunas';
		case 'partial':
			return 'Sebagian';
		case 'unpaid':
			return 'Belum dibayar';
		case 'overdue':
			return 'Terlambat';
		case 'draft':
			return 'Draf';
		case 'cancelled':
			return 'Dibatalkan';
		case 'carried':
			return 'Dialihkan';
		case 'available':
			return 'Tersedia';
		case 'occupied':
			return 'Terisi';
		case 'maintenance':
			return 'Perbaikan';
		case 'pending':
			return 'Menunggu';
		case 'accepted':
			return 'Diterima';
		case 'rejected':
			return 'Ditolak';
		default:
			return state;
	}
}

export function methodLabel(method: string): string {
	switch (method) {
		case 'cash':
			return 'Tunai';
		case 'transfer':
			return 'Transfer bank';
		case 'qris':
			return 'QRIS';
		default:
			return 'Lainnya';
	}
}

export function chargeModeLabel(mode: string): string {
	switch (mode) {
		case 'included':
			return 'Termasuk sewa';
		case 'fixed':
			return 'Biaya tetap';
		case 'metered':
			return 'Sesuai meteran';
		default:
			return mode;
	}
}

export function expenseCategoryLabel(cat: string): string {
	switch (cat) {
		case 'maintenance':
			return 'Perawatan';
		case 'electricity':
			return 'Listrik';
		case 'water':
			return 'Air';
		case 'internet':
			return 'Internet';
		case 'cleaning':
			return 'Kebersihan';
		case 'tax':
			return 'Pajak & retribusi';
		default:
			return 'Lainnya';
	}
}

export function roleLabel(role: string): string {
	switch (role) {
		case 'owner':
			return 'Pemilik';
		case 'staff':
			return 'Staf';
		case 'tenant':
			return 'Penyewa';
		default:
			return role;
	}
}

export function formatBytes(bytes: number): string {
	if (bytes < 1024) return `${bytes} B`;
	if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
	return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function initials(name: string): string {
	return name
		.split(/\s+/)
		.filter(Boolean)
		.slice(0, 2)
		.map((s) => s[0]?.toUpperCase() ?? '')
		.join('');
}

export function compactRupiah(val: number): string {
	if (val >= 1_000_000) {
		const m = val / 1_000_000;
		return `${m % 1 === 0 ? m.toFixed(0) : m.toFixed(1).replace('.', ',')} jt`;
	}
	if (val >= 1_000) {
		return `${Math.round(val / 1_000)} rb`;
	}
	return String(val);
}

/** Parse digits from a Rupiah text input into an integer */
export function parseRupiahInput(raw: string): number {
	const digits = raw.replace(/\D/g, '');
	return digits ? parseInt(digits, 10) : 0;
}
