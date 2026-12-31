import type { Element } from "../dom/element"
import type { App } from "./app"
import { BaseComponent, ButtonComponent, DropdownComponent, TextComponent } from "./controls"
import { Modal } from "./popups"

const ID_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/

class NewSecretModal extends Modal {
	constructor(
		app: App,
		readonly $created: (id: string) => void,
	) {
		super(app)
		this.setTitle("Add secret")
		const name = new TextComponent(this.contentEl).setPlaceholder("Name")
		const secret = new TextComponent(this.contentEl).setPlaceholder("Secret")
		secret.inputEl.type = "password"
		const save = new ButtonComponent(this.contentEl)
			.setButtonText("Save")
			.setCta()
			.setDisabled(true)
			.onClick(() => {
				app.secretStorage.setSecret(name.getValue(), secret.getValue())
				this.close()
				this.$created(name.getValue())
			})
		const check = () =>
			void save.setDisabled(!ID_PATTERN.test(name.getValue()) || !secret.getValue())
		name.onChange(check)
		secret.onChange(check)
	}
}

/** Lets the reader pick which stored secret a plugin uses. Its value is the secret's name. */
export class SecretComponent extends BaseComponent {
	readonly #app: App
	readonly #choices: DropdownComponent
	readonly #add: ButtonComponent
	#value = ""
	#changed: ((value: string | null) => unknown) | null = null

	constructor(app: App, containerEl: Element) {
		super()
		this.#app = app
		this.#choices = new DropdownComponent(containerEl).onChange((id) => this.#choose(id))
		this.#add = new ButtonComponent(containerEl)
			.setButtonText("Add secret")
			.onClick(() => new NewSecretModal(app, (id) => this.#choose(id)).open())
		this.#fill()
	}

	setValue(value: string): this {
		this.#value = value
		this.#fill()
		return this
	}

	onChange(callback: (value: string | null) => unknown): this {
		this.#changed = callback
		return this
	}

	override setDisabled(disabled: boolean): this {
		this.#choices.setDisabled(disabled)
		this.#add.setDisabled(disabled)
		return super.setDisabled(disabled)
	}

	#choose(id: string): void {
		this.setValue(id)
		this.#app.$watch(this.#changed?.(id || null))
	}

	#fill(): void {
		const ids = new Set(this.#app.secretStorage.listSecrets())
		if (this.#value) ids.add(this.#value)
		this.#choices.selectEl.replaceChildren()
		this.#choices.addOption("", "None")
		for (const id of ids) this.#choices.addOption(id, id)
		this.#choices.setValue(this.#value)
	}
}
