package kelvaroq.ui {
    import flash.display.Sprite;
    import flash.events.Event;
    import flash.system.ApplicationDomain;

    // The three drawings and this controller share a private, single-frame parent.
    public final class PromptLayers extends Sprite {
        private var shown:int = -1;

        public function PromptLayers() {
            addEventListener(Event.ADDED_TO_STAGE, attach);
            addEventListener(Event.REMOVED_FROM_STAGE, detach);
        }

        private function attach(event:Event):void {
            shown = -1;
            addEventListener(Event.ENTER_FRAME, refresh);
            refresh(event);
        }

        private function detach(event:Event):void {
            removeEventListener(Event.ENTER_FRAME, refresh);
        }

        private function refresh(event:Event):void {
            if (!parent || parent.numChildren != 4) return;
            var family:Object = ApplicationDomain.currentDomain.getDefinition("kelvaroq.ui.PromptFamily");
            var next:int = family === String ? 1 : family === Number ? 2 : 0;
            if (next == shown) return;
            for (var i:int = 0; i < 3; ++i) {
                parent.getChildAt(i).visible = (i == next);
            }
            shown = next;
        }
    }
}

package kelvaroq.ui {
    // Default artwork in domains that resolve the probe locally.
    public final class PromptFamily {}
}

