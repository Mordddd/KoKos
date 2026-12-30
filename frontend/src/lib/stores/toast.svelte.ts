export type ToastKind = 'ok' | 'error' | 'info';

export type ToastItem = {
	id: number;
	kind: ToastKind;
	message: string;
};

class ToastStore {
	items = $state<ToastItem[]>([]);
	private seq = 1;

	show(message: string, kind: ToastKind = 'info', duration = 3600) {
		const id = this.seq++;
		this.items = [...this.items, { id, kind, message }];
		setTimeout(() => this.dismiss(id), duration);
	}

	ok(message: string) {
		this.show(message, 'ok');
	}

	error(message: string) {
		this.show(message, 'error', 4800);
	}

	dismiss(id: number) {
		this.items = this.items.filter((t) => t.id !== id);
	}
}

export const toast = new ToastStore();
