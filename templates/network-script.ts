import { NetworkScript } from 'easel-net';

/** Describe what this script does. Its object needs a Network Object component too. */
export class NewScript extends NetworkScript {
  static scriptName = 'newScript';

  /**
   * Has the same value for all players. Only rules can change it.
   * @synced
   */
  isOn = false;

  /** Runs in every game, each frame. Read the keyboard here, and call a rule. */
  update(): void {
    // if (this.app.keyboard!.wasPressed(KEY_E)) this.toggle(); // KEY_E is from 'playcanvas'
  }

  /**
   * A rule. It runs once for everyone: on the server, or in the game of someone who plays alone.
   * Any player can call it at any time, so check here whether this.caller may do that.
   * @server
   */
  toggle(): void {
    this.isOn = !this.isOn;
  }

  /** Runs in every game when isOn changed, and once at the start. Show things here. */
  isOnChanged(isOn: boolean): void {
    console.log(`${this.entity.name} is ${isOn ? 'on' : 'off'}`);
  }
}
