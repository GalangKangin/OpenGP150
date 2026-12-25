// SPDX-License-Identifier: GPL-3.0-only
// Thin zero-dependency WebAssembly loader for the OpenGP150 1:1 firmware simulator.
(function (global) {
  'use strict';

  var LCD_W = 320;
  var LCD_H = 240;

  async function instantiateWasm(url) {
    var resp = await fetch(url);
    if (!resp.ok) {
      throw new Error('HTTP ' + resp.status + ' while fetching ' + url);
    }
    if (typeof WebAssembly.instantiateStreaming === 'function') {
      try {
        var streamed = await WebAssembly.instantiateStreaming(resp.clone(), {});
        return streamed.instance;
      } catch (_streamErr) {
        /* Fallback when static host omits application/wasm Content-Type */
      }
    }
    var bytes = await resp.arrayBuffer();
    var instantiated = await WebAssembly.instantiate(bytes, {});
    return instantiated.instance;
  }

  function createController(instance) {
    var ex = instance.exports;
    var offscreen = document.createElement('canvas');
    offscreen.width = LCD_W;
    offscreen.height = LCD_H;
    var offCtx = offscreen.getContext('2d');
    var imgData = offCtx.createImageData(LCD_W, LCD_H);

    ex.fw_init();

    function blit(canvas) {
      if (!canvas) return;
      var ptr = ex.fw_frame_ptr();
      var len = ex.fw_frame_len();
      var src = new Uint8ClampedArray(ex.memory.buffer, ptr, len);
      imgData.data.set(src);
      offCtx.putImageData(imgData, 0, 0);

      var ctx = canvas.getContext('2d');
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(offscreen, 0, 0, canvas.width, canvas.height);
    }

    return {
      exports: ex,
      blit: blit,
      render: function (canvas) {
        ex.fw_render();
        blit(canvas);
      },
      tick: function (dtMs, canvas) {
        ex.fw_tick(dtMs >>> 0);
        blit(canvas);
      },
      turnPara: function (delta, canvas) {
        ex.fw_turn_para(delta | 0);
        blit(canvas);
      },
      pressPara: function (canvas) {
        ex.fw_press_para();
        blit(canvas);
      },
      pressBack: function (canvas) {
        ex.fw_press_back();
        blit(canvas);
      },
      pressGlobal: function (canvas) {
        ex.fw_press_global();
        blit(canvas);
      },
      pressFs: function (idx, longPress, canvas) {
        ex.fw_press_fs(idx | 0, longPress ? 1 : 0);
        blit(canvas);
      },
      turnKnob: function (idx, delta, canvas) {
        ex.fw_turn_knob(idx | 0, delta | 0);
        blit(canvas);
      },
      jumpScreen: function (screenId, canvas) {
        ex.fw_jump_screen(screenId | 0);
        blit(canvas);
      },
      strum: function (canvas) {
        ex.fw_strum();
        blit(canvas);
      },
      getScreenId: function () {
        return typeof ex.fw_get_screen_id === 'function' ? ex.fw_get_screen_id() : 0;
      },
      getCpuPct: function () {
        return typeof ex.fw_get_cpu_pct === 'function' ? ex.fw_get_cpu_pct() : 0;
      },
      getMeterPct: function () {
        return typeof ex.fw_get_meter_pct === 'function' ? ex.fw_get_meter_pct() : 0;
      }
    };
  }

  global.OpenGP150WasmSim = {
    load: async function (url) {
      var instance = await instantiateWasm(url || 'wasm/opengp150_fw_sim.wasm');
      return createController(instance);
    }
  };
})(window);
