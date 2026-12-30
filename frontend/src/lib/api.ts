import { goto } from '$app/navigation';

export class ApiError extends Error {
	status: number;
	code: string;
	fields: Record<string, string>;

	constructor(status: number, code: string, message: string, fields: Record<string, string> = {}) {
		super(message);
		this.status = status;
		this.code = code;
		this.fields = fields;
	}
}

type RequestOptions = {
	method?: 'GET' | 'POST' | 'PUT' | 'DELETE';
	body?: unknown;
	formData?: FormData;
	redirectOn401?: boolean;
};

export async function api<T = unknown>(path: string, opts: RequestOptions = {}): Promise<T> {
	const method = opts.method ?? 'GET';
	const headers: Record<string, string> = {};
	if (method !== 'GET') {
		headers['X-Requested-With'] = 'Kosan';
	}
	let body: BodyInit | undefined;
	if (opts.formData) {
		body = opts.formData;
	} else if (opts.body !== undefined) {
		headers['Content-Type'] = 'application/json';
		body = JSON.stringify(opts.body);
	}

	const res = await fetch(path.startsWith('/api') ? path : `/api${path}`, {
		method,
		headers,
		body,
		credentials: 'include'
	});

	if (res.status === 401 && opts.redirectOn401 !== false && typeof window !== 'undefined') {
		if (!window.location.pathname.startsWith('/masuk')) {
			goto('/masuk');
		}
	}

	const ct = res.headers.get('content-type') || '';
	const isJson = ct.includes('application/json');
	const data = isJson ? await res.json().catch(() => null) : null;

	if (!res.ok) {
		const err = data?.error;
		throw new ApiError(
			res.status,
			err?.code ?? 'error',
			err?.message ?? 'Permintaan tidak dapat diproses',
			err?.fields ?? {}
		);
	}

	return data as T;
}

export async function downloadCsv(path: string, fallbackName: string): Promise<void> {
	const res = await fetch(path.startsWith('/api') ? path : `/api${path}`, {
		credentials: 'include'
	});
	if (!res.ok) {
		throw new ApiError(res.status, 'download_failed', 'Gagal mengunduh berkas CSV');
	}
	const blob = await res.blob();
	const disp = res.headers.get('content-disposition') || '';
	const match = disp.match(/filename="([^"]+)"/);
	const name = match?.[1] ?? fallbackName;
	const url = URL.createObjectURL(blob);
	const a = document.createElement('a');
	a.href = url;
	a.download = name;
	document.body.appendChild(a);
	a.click();
	a.remove();
	setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function qs(params: Record<string, string | number | boolean | null | undefined>): string {
	const sp = new URLSearchParams();
	for (const [k, v] of Object.entries(params)) {
		if (v !== undefined && v !== null && String(v).trim() !== '') {
			sp.set(k, String(v));
		}
	}
	const str = sp.toString();
	return str ? `?${str}` : '';
}
